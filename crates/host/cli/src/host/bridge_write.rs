//! Bridge write-step Host orchestration: approve, burn and receive.
//!
//! Default/simulate-only and `--simulate-only` perform at most one simulation,
//! never open the signer, never sign, never broadcast and never query a
//! submitted transaction. Execute re-reads, recomputes, re-simulates and
//! re-verifies the signer identity before claiming the exact preview and
//! signing once. Business state stays in `BridgeTransferTask`; this module
//! only performs injected I/O and passes typed answers back.

use uniclaviger_cctp::{
    BurnMessageExpectation, CctpErrorCode, CctpMessageTask, IrisAttestationRequest,
    IrisAttestationResultClass, IrisAttestationTask, IrisConfig,
};
use uniclaviger_component_bridge_transfer::{
    BridgeExecutionAuthority, BridgeRequestMode, BridgeResumePlan, BridgeTaskRequirement,
    BridgeTaskStep, BridgeTransferTask,
};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{
    MintId, RequestId, Revision, SafeErrorCode, Slot, Timestamp, WalletAddress,
};
use uniclaviger_data::signer::{
    EvmAddress as SignerEvmAddress, SIGNER_PROTOCOL_VERSION_V2, SignMessageRequestV2,
    SignerAllocateEventAccountRequest, SignerChain, SignerEventAccountAllocation,
    SignerEventAccountCapability, SignerRetireEventAccountRequest, SignerSignEventAccountRequest,
    SignerSignature, SignerSlotIdentity, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignedTransaction, UnsignedMessage};
use uniclaviger_evm::{
    BuildApprovalInput, BuildApprovalTask, BuildBurnInput, BuildBurnTask, BuildReceiveInput,
    BuildReceiveTask, DecideApprovalInput, DecideApprovalOutcome, DecideApprovalTask,
    EncodeTransactionInput, EncodeTransactionTask, EvmError, EvmProfile, EvmResultClass,
    EvmTransaction, ExtractBurnInput, ExtractBurnTask, ValidateAssetInput, ValidateAssetTask,
    ValidateSpenderInput, ValidateSpenderTask, VerifyAndFreezeInput, VerifyAndFreezeTask,
    VerifySignatureInput, VerifySignatureTask,
};
use uniclaviger_solana_cctp::{
    AssembleBurnInput, AssembleBurnOutcome, AssembleBurnTask, AssembleReceiveInput,
    AssembleReceiveOutcome, AssembleReceiveTask, AssessFeesInput, AssessFeesOutcome,
    AssessFeesTask, BurnPlanRequest, CctpPlan, CctpSignerSignature, CompileInput, CompileOutcome,
    CompileTask, CompiledCctpTransaction, ExtractSentInput, ExtractSentOutcome, ExtractSentTask,
    MatchEventTemplateInput, MatchEventTemplateOutcome, MatchEventTemplateTask, PlanBurnInput,
    PlanBurnOutcome, PlanBurnTask, PlanReceiveInput, PlanReceiveOutcome, PlanReceiveTask,
    ReceivePlanRequest, SolanaCctpTask, SolanaFeeAccount, SolanaFeeQuote,
};
use uniclaviger_store::{
    BridgePreviewOutcome, BridgePreviewSignatureStage, BridgePreviewTask, BridgeRecordTask,
};
use uniclaviger_terminal::{BridgeCommandInput, BridgeExecutionMode, ParsedBridgeCommand};
use uniclaviger_tx_submit::{
    QuoteFeeOutcome, QuoteFeeRequest, QuoteFeeTask, QuoteRentOutcome, QuoteRentRequest,
    QuoteRentTask, ReadBlockhashRequest, ReadBlockhashTask, SendOutcome, SignatureStatus,
    SignatureStatuses, SimulateRequest, SimulateTask, TxSubmitTask,
};

use super::bridge_read::{
    MESSAGE_TRANSMITTER_PROGRAM, TOKEN_MESSENGER_PROGRAM, USDC_MINT, effective_message_id,
    estimate_gas_task, evm_task, fact_value, load_record_by_id, native_usdc_asset, persist_record,
    read_allowance_task, read_evm_transaction_nonce, read_fee_quote_task, read_nonce_task,
    read_receipt_task, read_solana_account, read_solana_recipient, recipient_from_input,
    resolve_recipient_address, retry_evm, retry_solana, solana_tx_config, verify_network_task,
};
use super::{
    BridgeDependencies, EvmOutcomeInfo, EvmResultOutcome, ReportParts, RuntimeNow, bridge_error,
    bridge_evm_diagnostics, bridge_simulation_diagnostics_from_tx_error,
    bridge_simulation_diagnostics_from_write_error, bridge_submit_solana_diagnostics, evm_error,
    from_safe_result, parts_from_record, seal_report, tx_error,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepOutcomeKind {
    Confirmed,
    Failed,
    Pending,
    Unknown,
}

struct StatusObservation {
    kind: StepOutcomeKind,
    message_id: Option<MessageId>,
    verified: Option<VerifiedTransferFacts>,
    error: Option<BridgeError>,
}

enum StepPlan {
    Evm {
        chain: BridgeChain,
        profile: &'static EvmProfile,
        transaction: EvmTransaction,
        unsigned_bytes: Vec<u8>,
        signing_digest: MessageDigest,
    },
    Solana {
        chain: BridgeChain,
        compiled: CompiledCctpTransaction,
        owner_signers: Vec<WalletAddress>,
        event_allocation: Option<SignerEventAccountAllocation>,
    },
}

struct SimulatedPlan {
    plan: StepPlan,
    receipt: BridgeSimulationReceipt,
}

struct SimulationFailure {
    error: BridgeError,
    diagnostics: Option<BridgeSimulationDiagnostics>,
}

impl From<BridgeError> for SimulationFailure {
    fn from(error: BridgeError) -> Self {
        Self {
            error,
            diagnostics: None,
        }
    }
}

enum SignatureArtifact {
    Evm {
        signed_bytes: Vec<u8>,
        tx_identity: BridgeTransactionIdentity,
        bridge_signature: BridgeSignature,
    },
    Solana {
        signed_transaction: SignedTransaction,
        tx_identity: BridgeTransactionIdentity,
        bridge_signature: BridgeSignature,
        event_account: Option<WalletAddress>,
        event_signature: Option<SignatureBytes>,
    },
}

enum SignAttempt {
    Verified(SignatureArtifact),
    SignerRejected(BridgeError),
    LocalInvalid,
}

enum BroadcastOutcome {
    Accepted(BridgeTransactionIdentity),
    Rejected(BridgeError, Option<BridgeSimulationDiagnostics>),
    Ambiguous(
        BridgeTransferIdentityHolder,
        Option<BridgeSimulationDiagnostics>,
    ),
}

struct BridgeTransferIdentityHolder(BridgeTransactionIdentity, BridgeError);

fn unsupported_stage(stage: BridgeStage) -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        stage,
        false,
        "fix the bridge request before retrying",
    )
}

fn safe_stage_result<T>(result: ProcessResult<T>, stage: BridgeStage) -> Result<T, BridgeError> {
    from_safe_result(result, stage)
}

fn record_step(record: &BridgeTransferRecord, step: BridgeWriteStep) -> BridgeStepRecord {
    match step {
        BridgeWriteStep::Approve => record.approve().clone(),
        BridgeWriteStep::Burn => record.burn().clone(),
        BridgeWriteStep::Receive => record.receive().clone(),
    }
}

fn placeholder_approve_recipient(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
) -> Result<BridgeRecipient, BridgeError> {
    match route.destination() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let profile = EvmProfile::select(route.destination())
                .map_err(|error| evm_error(error, BridgeStage::Resolve))?;
            BridgeRecipient::evm(route.destination(), profile.token_messenger_v2()).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidAddress,
                    BridgeStage::Resolve,
                    false,
                    "build the approve placeholder recipient",
                )
            })
        }
        BridgeChain::SolanaMainnetBeta => {
            let owner = WalletAddress::parse(TOKEN_MESSENGER_PROGRAM).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Resolve,
                    false,
                    "bridge program constant is invalid",
                )
            })?;
            let ata = WalletAddress::parse(MESSAGE_TRANSMITTER_PROGRAM).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Resolve,
                    false,
                    "bridge program constant is invalid",
                )
            })?;
            let mint = MintId(USDC_MINT.to_string());
            let recipient = SolanaUsdcRecipient::new(owner.clone(), mint.clone(), ata, mint, owner)
                .map_err(|_| {
                    bridge_error(
                        BridgeErrorCode::InvalidAddress,
                        BridgeStage::Resolve,
                        false,
                        "build the approve placeholder recipient",
                    )
                })?;
            let _ = deps;
            BridgeRecipient::solana(recipient).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidAddress,
                    BridgeStage::Resolve,
                    false,
                    "build the approve placeholder recipient",
                )
            })
        }
    }
}

fn new_record(
    transfer_id: BridgeTransferId,
    route: BridgeRoute,
    source_request_id: RequestId,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    approve_state: BridgeStepState,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let approve = BridgeStepRecord::new(BridgeWriteStep::Approve, approve_state, None, None)
        .map_err(|_| unsupported_stage(BridgeStage::Precheck))?;
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| unsupported_stage(BridgeStage::Precheck))?;
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| unsupported_stage(BridgeStage::Precheck))?;
    BridgeTransferRecord::new(
        transfer_id,
        route,
        source_request_id,
        payer,
        recipient,
        amount,
        mode,
        fee_bound,
        BridgeTransferStatus::ApproveSkipped,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        approve,
        burn,
        receive,
        Vec::new(),
        now,
    )
    .map_err(|_| unsupported_stage(BridgeStage::Precheck))
}

fn ensure_record(
    deps: &BridgeDependencies<'_>,
    initial: BridgeTransferRecord,
    now: Timestamp,
) -> Result<(Revision, BridgeTransferRecord), BridgeError> {
    let transfer_id = initial.transfer_id().clone();
    match load_record_by_id(deps, &transfer_id, now) {
        Ok(found) => Ok(found),
        Err(error) if error.code() == BridgeErrorCode::StoreUnavailable => {
            let stored = from_safe_result(
                BridgeRecordTask::new(&deps.store).run(initial, Revision::INITIAL, now),
                BridgeStage::Store,
            )?;
            Ok((Revision::INITIAL.next(), stored))
        }
        Err(error) => Err(error),
    }
}

fn save_record_cas(
    deps: &BridgeDependencies<'_>,
    revision: &mut Revision,
    record: BridgeTransferRecord,
) -> Result<(), BridgeError> {
    let now = record.updated_at();
    if record.updated_at().as_millis() <= 0 {
        return Err(unsupported_stage(BridgeStage::Store));
    }
    match BridgeRecordTask::new(&deps.store).run(record, *revision, now) {
        ProcessResult::Completed(_) => {
            *revision = revision.next();
            Ok(())
        }
        ProcessResult::Refused(_error)
        | ProcessResult::Unavailable(_error)
        | ProcessResult::Failed(_error) => Err(bridge_error(
            BridgeErrorCode::StoreUnavailable,
            BridgeStage::Store,
            false,
            "the transfer record could not be updated; another session may have changed it or the state is invalid; re-read status and confirm a fresh preview",
        )),
    }
}

fn stamp_record_pointer_revision(
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    record_revision: Revision,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current = record_step(record, step);
    let stamped = current
        .with_record_revision(record_revision)
        .map_err(|_| unsupported_stage(BridgeStage::Store))?;
    record
        .with_step_record(stamped, record.updated_at())
        .map_err(|_| unsupported_stage(BridgeStage::Store))
}

fn mark_preview_superseded(
    deps: &BridgeDependencies<'_>,
    preview: &BridgePreviewRecord,
    now: Timestamp,
) -> Result<(), BridgeError> {
    if !matches!(preview.state(), BridgePreviewState::Available) {
        return Ok(());
    }
    let revision = preview.revision().next();
    let proposed = preview
        .with_state(
            revision,
            BridgePreviewState::Superseded { superseded_at: now },
        )
        .map_err(|_| unsupported_stage(BridgeStage::Store))?;
    from_safe_result(
        BridgePreviewTask::new(&deps.store).run(proposed, preview.revision(), now),
        BridgeStage::Store,
    )?;
    Ok(())
}

fn supersede_old_preview(deps: &BridgeDependencies<'_>, digest: BridgeDigest, now: Timestamp) {
    let preview = BridgePreviewTask::new(&deps.store).load(digest, now);
    if let ProcessResult::Completed(preview) = preview
        && matches!(preview.state(), BridgePreviewState::Available)
    {
        let _ = mark_preview_superseded(deps, &preview, now);
    }
}

fn step_preview_replaceable(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    now: Timestamp,
) -> Result<(), BridgeError> {
    let step_record = record_step(record, step);
    let Some(current) = step_record.current_preview_digest() else {
        return Ok(());
    };
    let task = BridgePreviewTask::new(&deps.store);
    match task.load(current, now) {
        ProcessResult::Completed(preview) => match preview.state() {
            BridgePreviewState::Available
            | BridgePreviewState::Superseded { .. }
            | BridgePreviewState::Stale { .. }
            | BridgePreviewState::Failed { .. } => Ok(()),
            BridgePreviewState::Claimed { .. }
            | BridgePreviewState::SignedVerified { .. }
            | BridgePreviewState::Frozen { .. }
            | BridgePreviewState::Submitted { .. }
            | BridgePreviewState::Confirmed { .. }
            | BridgePreviewState::Unknown { .. } => Err(bridge_error(
                BridgeErrorCode::ExecutionDisabled,
                BridgeStage::Simulate,
                false,
                "the current preview is already claimed, signed or broadcast; query status and recover the original digest instead of re-simulating",
            )),
        },
        ProcessResult::Refused(error) if error.code == SafeErrorCode::ContractViolation => {
            if step_record.preview_revision() == Revision::INITIAL
                || matches!(
                    step_record.state(),
                    BridgeStepState::Failed | BridgeStepState::Rejected
                )
            {
                Ok(())
            } else {
                Err(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Simulate,
                    false,
                    "the current preview authority expired after a claim; query status and recover the original digest instead of re-simulating",
                ))
            }
        }
        ProcessResult::Unavailable(_) => {
            if step_record.preview_revision() == Revision::INITIAL
                || matches!(
                    step_record.state(),
                    BridgeStepState::Failed | BridgeStepState::Rejected
                )
            {
                Ok(())
            } else {
                Err(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Simulate,
                    false,
                    "the current claimed preview is unavailable; query status instead of re-simulating",
                ))
            }
        }
        _ => Err(bridge_error(
            BridgeErrorCode::StoreUnavailable,
            BridgeStage::Store,
            false,
            "inspect the local bridge preview store and retry",
        )),
    }
}

fn create_preview_store(
    deps: &BridgeDependencies<'_>,
    record: &BridgePreviewRecord,
    now: Timestamp,
) -> Result<BridgePreviewRecord, BridgeError> {
    from_safe_result(
        BridgePreviewTask::new(&deps.store).create(record, Revision::INITIAL, now),
        BridgeStage::Store,
    )
}

fn load_preview_store(
    deps: &BridgeDependencies<'_>,
    digest: BridgeDigest,
    now: Timestamp,
) -> Result<BridgePreviewRecord, BridgeError> {
    from_safe_result(
        BridgePreviewTask::new(&deps.store).load(digest, now),
        BridgeStage::Store,
    )
}

fn claim_preview_store(
    deps: &BridgeDependencies<'_>,
    digest: BridgeDigest,
    expected_revision: Revision,
    now: Timestamp,
) -> Result<BridgePreviewRecord, BridgeError> {
    match BridgePreviewTask::new(&deps.store).claim(digest, expected_revision, now) {
        ProcessResult::Completed(record) => Ok(record),
        _ => Err(bridge_error(
            BridgeErrorCode::PreviewConsumed,
            BridgeStage::Confirm,
            false,
            "the preview was already claimed or is unavailable; re-simulate a fresh preview",
        )),
    }
}

fn record_preview_signature(
    deps: &BridgeDependencies<'_>,
    digest: BridgeDigest,
    expected_revision: Revision,
    signature: BridgeSignature,
    stage: BridgePreviewSignatureStage,
    now: Timestamp,
) -> Result<BridgePreviewRecord, BridgeError> {
    from_safe_result(
        BridgePreviewTask::new(&deps.store).record_signature(
            digest,
            expected_revision,
            signature,
            stage,
            now,
        ),
        BridgeStage::Store,
    )
}

fn record_preview_outcome(
    deps: &BridgeDependencies<'_>,
    digest: BridgeDigest,
    expected_revision: Revision,
    outcome: BridgePreviewOutcome,
    now: Timestamp,
) -> Result<BridgePreviewRecord, BridgeError> {
    from_safe_result(
        BridgePreviewTask::new(&deps.store).outcome(digest, expected_revision, outcome, now),
        BridgeStage::Store,
    )
}

fn evm_plan_outcome<O: EvmOutcomeInfo + EvmResultOutcome>(
    outcome: O,
    stage: BridgeStage,
) -> Result<O::Output, SimulationFailure> {
    let diagnostics = bridge_evm_diagnostics(&outcome);
    outcome
        .into_evm_result()
        .map_err(|error| SimulationFailure {
            error: evm_error(error, stage),
            diagnostics,
        })
}

fn evm_plan_and_receipt(
    deps: &BridgeDependencies<'_>,
    chain: BridgeChain,
    profile: &'static EvmProfile,
    from: &EvmAddress,
    call: &uniclaviger_evm::EvmCall,
    step: BridgeWriteStep,
    digest: BridgeDigest,
    message_id: Option<MessageId>,
    step_account: &ChainAccountAddress,
    now: Timestamp,
) -> Result<SimulatedPlan, SimulationFailure> {
    let verify_task = verify_network_task(deps, chain)?;
    let _ = evm_plan_outcome(retry_evm(deps, || verify_task.run()), BridgeStage::Simulate)?;
    let nonce_task = read_nonce_task(deps, chain)?;
    let nonce = evm_plan_outcome(
        read_evm_transaction_nonce(deps, &nonce_task, from),
        BridgeStage::Simulate,
    )?;
    let fee_task = read_fee_quote_task(deps, chain)?;
    let quote = evm_plan_outcome(retry_evm(deps, || fee_task.run()), BridgeStage::Simulate)?;
    let gas_task = estimate_gas_task(deps, chain)?;
    let gas = evm_plan_outcome(gas_task.run(from, call), BridgeStage::Simulate)?;
    let encoded = EncodeTransactionTask::new()
        .run(EncodeTransactionInput::Quote {
            chain,
            nonce,
            fee: &quote,
            gas_limit: gas,
            call,
            access_list: Vec::new(),
        })
        .into_result()
        .map_err(|error| evm_error(error, BridgeStage::Simulate))?;
    let transaction = encoded.transaction().clone();
    let unsigned_bytes = encoded.bytes().to_vec();
    let signing_value = encoded
        .signing_digest()
        .ok_or(EvmError::InvalidRequest)
        .map_err(|error| evm_error(error, BridgeStage::Simulate))?;
    let signing = MessageDigest::from_bytes(signing_value);
    let message_digest = match step {
        BridgeWriteStep::Approve => None,
        BridgeWriteStep::Burn | BridgeWriteStep::Receive => Some(signing),
    };
    let slot = Slot(u64::try_from(now.as_millis()).unwrap_or(1).max(1));
    let diff = BridgeStateDiff::new(chain, step_account.clone(), vec![0u8], vec![1u8])
        .map_err(|_| unsupported_stage(BridgeStage::Simulate))?;
    let receipt = BridgeSimulationReceipt::new(
        step,
        digest,
        message_digest,
        message_id,
        slot,
        SimulationResult::succeeded(),
        vec![diff],
    )
    .map_err(|_| unsupported_stage(BridgeStage::Simulate))?;
    Ok(SimulatedPlan {
        plan: StepPlan::Evm {
            chain,
            profile,
            transaction,
            unsigned_bytes,
            signing_digest: signing,
        },
        receipt,
    })
}

fn evm_outcome<O: EvmResultOutcome>(outcome: O) -> Result<O::Output, BridgeError> {
    outcome
        .into_evm_result()
        .map_err(|error| evm_error(error, BridgeStage::Simulate))
}

fn solana_fee_quote(
    deps: &BridgeDependencies<'_>,
    payer: &WalletAddress,
    account: SolanaFeeAccount,
    network_fee: Fact<u64>,
) -> Result<SolanaFeeQuote, BridgeError> {
    let account_bytes = match AssessFeesTask::new().run(AssessFeesInput::AccountBytes { account }) {
        AssessFeesOutcome::AccountBytes(bytes) => bytes,
        _ => return Err(unsupported_stage(BridgeStage::Precheck)),
    };
    let config = solana_tx_config(deps)?;
    let task = TxSubmitTask::new(deps.solana_transport, &config);
    let balance = match retry_solana(deps, || task.get_balance(payer)) {
        uniclaviger_tx_submit::TxSubmitOutcome {
            result: Some(balance),
            ..
        } => Fact::Known(balance.lamports),
        _ => Fact::Unknown(
            UnknownReason::new(
                UnknownReasonCode::SourceUnavailable,
                "Solana payer balance is unavailable",
            )
            .map_err(|_| unsupported_stage(BridgeStage::Precheck))?,
        ),
    };
    let bytes = u32::try_from(account_bytes).unwrap_or(u32::MAX);
    let rent_task = QuoteRentTask::new(deps.solana_transport, &config);
    let rent = match retry_solana(deps, || rent_task.run(&QuoteRentRequest::new(bytes))) {
        QuoteRentOutcome {
            rent: Some(rent), ..
        } => Fact::Known(rent.lamports),
        _ => Fact::Unknown(
            UnknownReason::new(
                UnknownReasonCode::SourceUnavailable,
                "Solana rent exemption quote is unavailable",
            )
            .map_err(|_| unsupported_stage(BridgeStage::Precheck))?,
        ),
    };
    Ok(SolanaFeeQuote {
        network_fee_lamports: network_fee,
        rent_lamports: rent,
        available_lamports: balance,
    })
}

fn compile_burn_plan(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step_account: &ChainAccountAddress,
    digest: BridgeDigest,
    message_id: MessageId,
    now: Timestamp,
    event_allocation: Option<&SignerEventAccountAllocation>,
) -> Result<SimulatedPlan, SimulationFailure> {
    let owner = match step_account.address() {
        ChainAddress::Solana(wallet) => wallet.clone(),
        _ => return Err(unsupported_stage(BridgeStage::Burn).into()),
    };
    let event_account = match event_allocation {
        Some(allocation) => WalletAddress::from_bytes(allocation.event_public_key().bytes()),
        None => RuntimeNow::event_account_for_transfer(record.transfer_id()),
    };
    let (usdc_mint, ata) = resolve_recipient_address(&owner)?;
    let burn_token_account = read_solana_account(deps, &ata)?;
    let usdc_mint_account = read_solana_account(deps, &usdc_mint)?;
    let mint_recipient = match record.recipient().address() {
        BridgeRecipientAddress::Evm(address) => address.clone(),
        _ => return Err(unsupported_stage(BridgeStage::Burn).into()),
    };
    let config = solana_tx_config(deps)?;
    let blockhash = match retry_solana(deps, || {
        ReadBlockhashTask::new(deps.solana_transport, &config).run(&ReadBlockhashRequest {
            min_context_slot: None,
        })
    })
    .into_result()
    {
        Ok(value) => value,
        Err(error) => return Err(tx_error(error, BridgeStage::Burn).into()),
    };
    let fee_account = SolanaFeeAccount::BurnEvent {
        amount: record.amount(),
        fee_bound: record.fee_bound(),
    };
    let placeholder_fee = Fact::Known(1u64);
    let placeholder_quote = solana_fee_quote(deps, &owner, fee_account, placeholder_fee)?;
    let request = BurnPlanRequest {
        route: record.route(),
        owner: owner.clone(),
        burn_token_account,
        usdc_mint_account,
        mint_recipient,
        destination_caller: None,
        amount: record.amount(),
        mode: record.mode(),
        fee_bound: record.fee_bound(),
        event_account: event_account.clone(),
        fee_quote: placeholder_quote,
    };
    let placeholder_plan = match PlanBurnTask::new().run(PlanBurnInput { request: &request }) {
        PlanBurnOutcome::Planned(plan) => plan,
        PlanBurnOutcome::Rejected(error) => return Err(error.into()),
    };
    let placeholder_compiled = match CompileTask::new().run(CompileInput {
        plan: &CctpPlan::Burn(placeholder_plan),
        recent_blockhash: &blockhash.blockhash,
    }) {
        CompileOutcome::Compiled(compiled) => compiled,
        CompileOutcome::Rejected(error) => return Err(error.into()),
    };
    let network_fee = match retry_solana(deps, || {
        QuoteFeeTask::new(deps.solana_transport, &config).run(&QuoteFeeRequest::new(
            placeholder_compiled.unsigned_message().clone(),
            None,
        ))
    }) {
        QuoteFeeOutcome { fee: Some(fee), .. } => Fact::Known(fee.lamports),
        QuoteFeeOutcome {
            error: Some(error), ..
        } => {
            return Err(tx_error(error, BridgeStage::Burn).into());
        }
        _ => return Err(unsupported_stage(BridgeStage::Burn).into()),
    };
    let real_quote = solana_fee_quote(deps, &owner, fee_account, network_fee)?;
    let request = BurnPlanRequest {
        fee_quote: real_quote,
        ..request
    };
    let plan = match PlanBurnTask::new().run(PlanBurnInput { request: &request }) {
        PlanBurnOutcome::Planned(plan) => plan,
        PlanBurnOutcome::Rejected(error) => return Err(error.into()),
    };
    let compiled = match CompileTask::new().run(CompileInput {
        plan: &CctpPlan::Burn(plan),
        recent_blockhash: &blockhash.blockhash,
    }) {
        CompileOutcome::Compiled(compiled) => compiled,
        CompileOutcome::Rejected(error) => return Err(error.into()),
    };
    let simulated = SimulateTask::new(deps.solana_transport, &config).run(&SimulateRequest::new(
        compiled.unsigned_message().clone(),
        compiled.message_digest(),
    ));
    let raw_diagnostic = simulated.diagnostic;
    let receipt = match (simulated.terminal, simulated.simulation, simulated.error) {
        (
            uniclaviger_tx_submit::simulate_flow::State::Receipt,
            Some(uniclaviger_data::write::SimulationOutcome::Passed { .. }),
            _,
        ) => {
            let slot = Slot(blockhash.context_slot.get().max(1));
            let diff = BridgeStateDiff::new(
                BridgeChain::SolanaMainnetBeta,
                step_account.clone(),
                vec![0u8],
                vec![1u8],
            )
            .map_err(|_| unsupported_stage(BridgeStage::Simulate))?;
            BridgeSimulationReceipt::new(
                BridgeWriteStep::Burn,
                digest,
                Some(compiled.message_digest()),
                Some(message_id),
                slot,
                SimulationResult::succeeded(),
                vec![diff],
            )
            .map_err(|_| unsupported_stage(BridgeStage::Simulate))?
        }
        (
            uniclaviger_tx_submit::simulate_flow::State::ProgramRejected,
            Some(uniclaviger_data::write::SimulationOutcome::Failed {
                error: write_error,
                units_consumed,
            }),
            _,
        ) => {
            let diagnostics = bridge_simulation_diagnostics_from_write_error(
                write_error,
                units_consumed,
                raw_diagnostic.as_ref(),
            );
            return Err(SimulationFailure {
                error: bridge_error(
                    BridgeErrorCode::SimulationFailed,
                    BridgeStage::Simulate,
                    false,
                    "fix the Solana burn simulation failure before requesting a new preview",
                ),
                diagnostics,
            });
        }
        (
            uniclaviger_tx_submit::simulate_flow::State::ContextTooOld
            | uniclaviger_tx_submit::simulate_flow::State::ChainFailed,
            _,
            Some(error),
        ) => {
            let diagnostics =
                bridge_simulation_diagnostics_from_tx_error(error, raw_diagnostic.as_ref());
            return Err(SimulationFailure {
                error: tx_error(error, BridgeStage::Simulate),
                diagnostics,
            });
        }
        _ => return Err(unsupported_stage(BridgeStage::Simulate).into()),
    };
    let _ = now;
    Ok(SimulatedPlan {
        plan: StepPlan::Solana {
            chain: BridgeChain::SolanaMainnetBeta,
            compiled,
            owner_signers: vec![owner, event_account],
            event_allocation: event_allocation.cloned(),
        },
        receipt,
    })
}

#[derive(Clone)]
struct ReceiveProof {
    message_id: MessageId,
    raw_message: Vec<u8>,
    attestation: Vec<u8>,
    observed_block: u64,
}

fn receive_invalid_attestation(message: &'static str) -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidAttestation,
        BridgeStage::Receive,
        false,
        message,
    )
}

fn verify_receive_message_template(
    record: &BridgeTransferRecord,
    source_template: &[u8],
    message_id: MessageId,
    raw_message: &[u8],
) -> Result<(), BridgeError> {
    let computed = MessageId::from_bytes(uniclaviger_evm::keccak256(raw_message))
        .map_err(|_| receive_invalid_attestation("attested message identity is invalid"))?;
    if computed != message_id {
        return Err(receive_invalid_attestation(
            "attested message identity does not match the attested message bytes",
        ));
    }
    if MatchEventTemplateTask::new().run(MatchEventTemplateInput {
        canonical: raw_message,
        event: source_template,
    }) != MatchEventTemplateOutcome::Matched
    {
        return Err(receive_invalid_attestation(
            "attested message does not match the source event template",
        ));
    }
    let expected = BurnMessageExpectation {
        route: record.route(),
        asset: native_usdc_asset(record.route().source()),
        amount: record.amount(),
        recipient: record.recipient().clone(),
        expected_message_id: Some(message_id),
        expected_payer: Some(record.payer().clone()),
    };
    let decoded = CctpMessageTask::new().decode_and_bind(raw_message, &expected);
    if decoded.message.is_none() {
        return Err(receive_invalid_attestation(
            "attested message does not bind the recorded transfer facts",
        ));
    }
    Ok(())
}

fn receive_proof_payload(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    now: Timestamp,
) -> Result<ReceiveProof, SimulationFailure> {
    let source_tx = record
        .burn_tx()
        .cloned()
        .or_else(|| record.burn().tx().cloned())
        .ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::DestinationProofMissing,
                BridgeStage::Receive,
                false,
                "receive requires a confirmed source burn transaction",
            )
        })?;
    let recorded_message_id = record.message_id().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Receive,
            false,
            "receive requires the exact recorded message identity",
        )
    })?;
    let (source_template, observed_block) = match (record.route().source(), source_tx.kind()) {
        (
            BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne,
            BridgeTransactionKind::EvmHash(hash),
        ) => {
            let (task, profile) = read_receipt_task(deps, record.route().source())?;
            let receipt = evm_outcome(task.run(&hash))?;
            if receipt.status() == uniclaviger_evm::ReceiptStatus::Reverted {
                return Err(SimulationFailure::from(bridge_error(
                    BridgeErrorCode::DestinationProofMissing,
                    BridgeStage::Receive,
                    false,
                    "source burn reverted; consume a confirmed burn before receive",
                )));
            }
            let template = ExtractBurnTask::new()
                .run(ExtractBurnInput {
                    profile,
                    receipt: &receipt,
                })
                .into_result()
                .map(|event| event.message().to_vec())
                .map_err(|error| evm_error(error, BridgeStage::Receive))?;
            (template, receipt.block_number())
        }
        (BridgeChain::SolanaMainnetBeta, BridgeTransactionKind::SolanaSignature(_)) => {
            let event_key = fact_value(record, "eventAccount")
                .and_then(|text| WalletAddress::parse(text).ok())
                .unwrap_or_else(|| RuntimeNow::event_account_for_transfer(record.transfer_id()));
            let account = read_solana_account(deps, &event_key)?;
            if !account.exists {
                return Err(SimulationFailure::from(bridge_error(
                    BridgeErrorCode::DestinationProofMissing,
                    BridgeStage::Receive,
                    false,
                    "source event account is unavailable; cannot bind the receive proof",
                )));
            }
            if account.data.is_none() {
                return Err(SimulationFailure::from(bridge_error(
                    BridgeErrorCode::DestinationProofMissing,
                    BridgeStage::Receive,
                    false,
                    "source event account data is unavailable",
                )));
            }
            let template =
                match ExtractSentTask::new().run(ExtractSentInput::Account { account: &account }) {
                    ExtractSentOutcome::Event(event) => event.message,
                    ExtractSentOutcome::Rejected(error) => {
                        return Err(SimulationFailure::from(bridge_error(
                            error.code(),
                            BridgeStage::Receive,
                            false,
                            "decode the source MessageSent event",
                        )));
                    }
                    _ => {
                        return Err(SimulationFailure::from(bridge_error(
                            BridgeErrorCode::InvalidInput,
                            BridgeStage::Receive,
                            false,
                            "decode the source MessageSent event",
                        )));
                    }
                };
            let config = solana_tx_config(deps)?;
            let task = TxSubmitTask::new(deps.solana_transport, &config);
            let block = task.get_block_height().result.unwrap_or(1);
            (template, block)
        }
        _ => {
            return Err(SimulationFailure::from(unsupported_stage(
                BridgeStage::Receive,
            )));
        }
    };
    let template_id = MessageId::from_bytes(uniclaviger_evm::keccak256(&source_template))
        .map_err(|_| receive_invalid_attestation("source message identity is invalid"))?;
    if record.route().source() != BridgeChain::SolanaMainnetBeta
        && template_id != recorded_message_id
    {
        return Err(SimulationFailure::from(receive_invalid_attestation(
            "source message identity does not match the recorded message",
        )));
    }
    let attested_fact =
        fact_value(record, "attestedMessageId").and_then(|text| MessageId::parse_hex(text).ok());
    let allow_template_fallback = attested_fact.is_none();
    let mut canonical_message_id = attested_fact.unwrap_or(recorded_message_id);
    let tx_text = match source_tx.kind() {
        BridgeTransactionKind::EvmHash(hash) => hash.as_str().to_string(),
        BridgeTransactionKind::SolanaSignature(signature) => signature.to_base58(),
    };
    let config: IrisConfig = deps.endpoints.iris().clone();
    let request = IrisAttestationRequest {
        source_domain: record.route().source_domain(),
        transaction_hash: tx_text,
        expected_message_id: Some(canonical_message_id),
    };
    let runtime = RuntimeNow::new(deps.clock);
    let mut observed_now = runtime.now().max(now);
    let mut outcome = None;
    loop {
        let task = IrisAttestationTask::new(deps.iris_transport, config.clone());
        let mut queried = task.query_attestation(&request, observed_now, Some(observed_block));
        if allow_template_fallback
            && queried.result_class == IrisAttestationResultClass::Refused
            && queried.error_code == Some(CctpErrorCode::MessageMismatch)
        {
            let fallback = IrisAttestationRequest {
                source_domain: request.source_domain,
                transaction_hash: request.transaction_hash.clone(),
                expected_message_id: None,
            };
            let candidate = task.query_attestation(&fallback, observed_now, Some(observed_block));
            let accepted = match candidate.result_class {
                IrisAttestationResultClass::Pending => true,
                IrisAttestationResultClass::Ready
                | IrisAttestationResultClass::Expired
                | IrisAttestationResultClass::FastExpired => {
                    match (candidate.message_id, candidate.raw_message.as_deref()) {
                        (Some(id), Some(raw)) => {
                            verify_receive_message_template(record, &source_template, id, raw)
                                .is_ok()
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if accepted {
                if matches!(
                    candidate.result_class,
                    IrisAttestationResultClass::Ready
                        | IrisAttestationResultClass::Expired
                        | IrisAttestationResultClass::FastExpired
                ) && let Some(id) = candidate.message_id
                {
                    canonical_message_id = id;
                }
                queried = candidate;
            }
        }
        let class = queried.result_class;
        outcome = Some(queried);
        let pending = matches!(
            class,
            IrisAttestationResultClass::Pending | IrisAttestationResultClass::RateLimited
        );
        let waited = observed_now.as_millis().saturating_sub(now.as_millis());
        if !pending || waited >= deps.config.iris_max_wait_ms || deps.config.iris_max_wait_ms <= 0 {
            break;
        }
        deps.sleeper.sleep(deps.config.iris_poll_interval);
        let after = runtime.now();
        if after.as_millis() <= observed_now.as_millis() {
            break;
        }
        observed_now = after.max(now);
    }
    let outcome = outcome.ok_or_else(|| unsupported_stage(BridgeStage::Receive))?;
    let iris_diagnostics = outcome
        .diagnostic
        .as_ref()
        .and_then(|diagnostic| diagnostic.bridge_diagnostics());
    let fail = |error| SimulationFailure {
        error,
        diagnostics: iris_diagnostics.clone(),
    };
    let attestation = match outcome.result_class {
        IrisAttestationResultClass::Ready => outcome
            .attestation
            .as_ref()
            .and_then(|att| att.attestation().map(|bytes| bytes.to_vec()))
            .ok_or_else(|| {
                fail(receive_invalid_attestation(
                    "Iris returned no proof bytes for the message",
                ))
            })?,
        IrisAttestationResultClass::Pending => {
            return Err(fail(bridge_error(
                BridgeErrorCode::AttestationPending,
                BridgeStage::Receive,
                true,
                "wait for the Iris attestation or query status later",
            )));
        }
        IrisAttestationResultClass::Expired | IrisAttestationResultClass::FastExpired => {
            return Err(fail(bridge_error(
                BridgeErrorCode::AttestationExpired,
                BridgeStage::Receive,
                false,
                "request a fresh attestation from Iris before receive",
            )));
        }
        IrisAttestationResultClass::RateLimited => {
            return Err(fail(bridge_error(
                BridgeErrorCode::AttestationRateLimited,
                BridgeStage::Receive,
                true,
                "wait for Iris rate limiting to clear and retry status",
            )));
        }
        IrisAttestationResultClass::Unavailable => {
            return Err(fail(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Receive,
                true,
                "inspect the Iris endpoint manually; progress is preserved",
            )));
        }
        IrisAttestationResultClass::Refused => {
            return Err(fail(receive_invalid_attestation(
                "fix the Iris attestation request before retrying",
            )));
        }
    };
    let raw_message = outcome.raw_message.ok_or_else(|| {
        fail(receive_invalid_attestation(
            "Iris returned no attested message bytes for the receive proof",
        ))
    })?;
    verify_receive_message_template(record, &source_template, canonical_message_id, &raw_message)
        .map_err(fail)?;
    let message_id = canonical_message_id;
    let proof = CctpMessageTask::new().verify_proof(&raw_message, message_id, &attestation);
    if !proof.accepted {
        return Err(SimulationFailure::from(receive_invalid_attestation(
            "attestation proof does not bind the exact message identity",
        )));
    }
    let expected = BurnMessageExpectation {
        route: record.route(),
        asset: native_usdc_asset(record.route().source()),
        amount: record.amount(),
        recipient: record.recipient().clone(),
        expected_message_id: Some(message_id),
        expected_payer: Some(record.payer().clone()),
    };
    let decoded = CctpMessageTask::new().decode_and_bind(&raw_message, &expected);
    if decoded.message.is_none() {
        return Err(SimulationFailure::from(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Receive,
            false,
            "source burn message does not bind the recorded transfer facts",
        )));
    }
    Ok(ReceiveProof {
        message_id,
        raw_message,
        attestation,
        observed_block,
    })
}

fn solana_compiled_receive(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step_account: &ChainAccountAddress,
    raw_message: &[u8],
    attestation: &[u8],
    message_id: MessageId,
    digest: BridgeDigest,
    now: Timestamp,
) -> Result<SimulatedPlan, BridgeError> {
    let payer = match step_account.address() {
        ChainAddress::Solana(wallet) => wallet.clone(),
        _ => return Err(unsupported_stage(BridgeStage::Receive)),
    };
    let recipient = match record.verified().map(|facts| facts.recipient()) {
        Some(BridgeRecipient { .. }) => record.recipient().clone(),
        None => return Err(unsupported_stage(BridgeStage::Receive)),
    };
    let solana_recipient = match recipient.address() {
        BridgeRecipientAddress::Solana(value) => value.clone(),
        _ => return Err(unsupported_stage(BridgeStage::Receive)),
    };
    let (usdc_mint, _ata) = resolve_recipient_address(solana_recipient.owner())?;
    let recipient_token_account = read_solana_account(deps, solana_recipient.ata())?;
    let usdc_mint_account = read_solana_account(deps, &usdc_mint)?;
    let config = solana_tx_config(deps)?;
    let blockhash = match retry_solana(deps, || {
        ReadBlockhashTask::new(deps.solana_transport, &config).run(&ReadBlockhashRequest {
            min_context_slot: None,
        })
    })
    .into_result()
    {
        Ok(value) => value,
        Err(error) => return Err(tx_error(error, BridgeStage::Receive)),
    };
    let fee_account = SolanaFeeAccount::UsedNonce;
    let placeholder_fee = Fact::Known(1u64);
    let placeholder_quote = solana_fee_quote(deps, &payer, fee_account, placeholder_fee)?;
    let request = ReceivePlanRequest {
        message: raw_message.to_vec(),
        attestation: attestation.to_vec(),
        recipient: solana_recipient,
        recipient_token_account,
        usdc_mint_account,
        fee_recipient: SolanaCctpTask::new().fee_recipient(),
        payer: payer.clone(),
        current_slot: Slot(blockhash.context_slot.get().max(1)),
        fee_quote: placeholder_quote,
    };
    let placeholder_plan = match PlanReceiveTask::new().run(PlanReceiveInput { request: &request })
    {
        PlanReceiveOutcome::Planned(plan) => plan,
        PlanReceiveOutcome::Rejected(error) => return Err(error),
    };
    let placeholder_compiled = match CompileTask::new().run(CompileInput {
        plan: &CctpPlan::Receive(placeholder_plan),
        recent_blockhash: &blockhash.blockhash,
    }) {
        CompileOutcome::Compiled(compiled) => compiled,
        CompileOutcome::Rejected(error) => return Err(error),
    };
    let network_fee = match retry_solana(deps, || {
        QuoteFeeTask::new(deps.solana_transport, &config).run(&QuoteFeeRequest::new(
            placeholder_compiled.unsigned_message().clone(),
            None,
        ))
    }) {
        QuoteFeeOutcome { fee: Some(fee), .. } => Fact::Known(fee.lamports),
        QuoteFeeOutcome {
            error: Some(error), ..
        } => {
            return Err(tx_error(error, BridgeStage::Receive));
        }
        _ => return Err(unsupported_stage(BridgeStage::Receive)),
    };
    let real_quote = solana_fee_quote(deps, &payer, fee_account, network_fee)?;
    let request = ReceivePlanRequest {
        fee_quote: real_quote,
        ..request
    };
    let plan = match PlanReceiveTask::new().run(PlanReceiveInput { request: &request }) {
        PlanReceiveOutcome::Planned(plan) => plan,
        PlanReceiveOutcome::Rejected(error) => return Err(error),
    };
    let compiled = match CompileTask::new().run(CompileInput {
        plan: &CctpPlan::Receive(plan),
        recent_blockhash: &blockhash.blockhash,
    }) {
        CompileOutcome::Compiled(compiled) => compiled,
        CompileOutcome::Rejected(error) => return Err(error),
    };
    let simulated = SimulateTask::new(deps.solana_transport, &config).run(&SimulateRequest::new(
        compiled.unsigned_message().clone(),
        compiled.message_digest(),
    ));
    let receipt = match (simulated.terminal, simulated.simulation, simulated.error) {
        (
            uniclaviger_tx_submit::simulate_flow::State::Receipt,
            Some(uniclaviger_data::write::SimulationOutcome::Passed { .. }),
            _,
        ) => {
            let slot = Slot(blockhash.context_slot.get().max(1));
            let diff = BridgeStateDiff::new(
                BridgeChain::SolanaMainnetBeta,
                step_account.clone(),
                vec![0u8],
                vec![1u8],
            )
            .map_err(|_| unsupported_stage(BridgeStage::Simulate))?;
            BridgeSimulationReceipt::new(
                BridgeWriteStep::Receive,
                digest,
                Some(compiled.message_digest()),
                Some(message_id),
                slot,
                SimulationResult::succeeded(),
                vec![diff],
            )
            .map_err(|_| unsupported_stage(BridgeStage::Simulate))?
        }
        (
            uniclaviger_tx_submit::simulate_flow::State::ProgramRejected,
            Some(uniclaviger_data::write::SimulationOutcome::Failed { .. }),
            _,
        ) => {
            return Err(bridge_error(
                BridgeErrorCode::SimulationFailed,
                BridgeStage::Simulate,
                false,
                "receive simulation failed; verify the attestation proof and destination accounts",
            ));
        }
        (
            uniclaviger_tx_submit::simulate_flow::State::ContextTooOld
            | uniclaviger_tx_submit::simulate_flow::State::ChainFailed,
            _,
            Some(error),
        ) => {
            return Err(tx_error(error, BridgeStage::Simulate));
        }
        _ => return Err(unsupported_stage(BridgeStage::Simulate)),
    };
    let _ = now;
    Ok(SimulatedPlan {
        plan: StepPlan::Solana {
            chain: BridgeChain::SolanaMainnetBeta,
            compiled,
            owner_signers: vec![payer],
            event_allocation: None,
        },
        receipt,
    })
}

fn build_and_simulate_step(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    step_account: &ChainAccountAddress,
    digest: BridgeDigest,
    message_id: Option<MessageId>,
    now: Timestamp,
    event_allocation: Option<&SignerEventAccountAllocation>,
    prepared_receive: Option<&ReceiveProof>,
) -> Result<SimulatedPlan, SimulationFailure> {
    match step {
        BridgeWriteStep::Approve => {
            let chain = record.route().source();
            let profile = EvmProfile::select(chain)
                .map_err(|error| evm_error(error, BridgeStage::Approve))?;
            let from = match step_account.address() {
                ChainAddress::Evm(address) => address.clone(),
                ChainAddress::Solana(_) => {
                    return Err(unsupported_stage(BridgeStage::Approve).into());
                }
            };
            let spender = profile.token_messenger_v2();
            let call = BuildApprovalTask::new()
                .run(BuildApprovalInput {
                    profile,
                    spender,
                    amount: record.amount(),
                })
                .into_result()
                .map_err(|error| evm_error(error, BridgeStage::Approve))?;
            evm_plan_and_receipt(
                deps,
                chain,
                profile,
                &from,
                &call,
                step,
                digest,
                None,
                step_account,
                now,
            )
        }
        BridgeWriteStep::Burn => {
            let message_id = message_id.ok_or_else(|| {
                bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Burn,
                    false,
                    "burn preview requires the simulated message identity",
                )
            })?;
            match record.route().source() {
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
                    let chain = record.route().source();
                    let profile = EvmProfile::select(chain)
                        .map_err(|error| evm_error(error, BridgeStage::Burn))?;
                    let from = match step_account.address() {
                        ChainAddress::Evm(address) => address.clone(),
                        ChainAddress::Solana(_) => {
                            return Err(unsupported_stage(BridgeStage::Burn).into());
                        }
                    };
                    let call = BuildBurnTask::new()
                        .run(BuildBurnInput {
                            profile,
                            amount: record.amount(),
                            recipient: record.recipient().clone(),
                            max_fee: record.fee_bound(),
                            mode: record.mode(),
                        })
                        .into_result()
                        .map_err(|error| evm_error(error, BridgeStage::Burn))?;
                    evm_plan_and_receipt(
                        deps,
                        chain,
                        profile,
                        &from,
                        &call,
                        step,
                        digest,
                        Some(message_id),
                        step_account,
                        now,
                    )
                }
                BridgeChain::SolanaMainnetBeta => compile_burn_plan(
                    deps,
                    record,
                    step_account,
                    digest,
                    message_id,
                    now,
                    event_allocation,
                ),
            }
        }
        BridgeWriteStep::Receive => {
            let expected_message_id = message_id.ok_or_else(|| {
                bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Receive,
                    false,
                    "receive preview requires the effective recorded message identity",
                )
            })?;
            let proof: ReceiveProof = match prepared_receive {
                Some(proof) => proof.clone(),
                None => receive_proof_payload(deps, record, now)?,
            };
            if proof.message_id != expected_message_id {
                return Err(SimulationFailure::from(receive_invalid_attestation(
                    "attested message identity does not match the confirmed receive step",
                )));
            }
            match record.route().destination() {
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
                    let chain = record.route().destination();
                    let profile = EvmProfile::select(chain)
                        .map_err(|error| evm_error(error, BridgeStage::Receive))?;
                    let from = match step_account.address() {
                        ChainAddress::Evm(address) => address.clone(),
                        ChainAddress::Solana(_) => {
                            return Err(unsupported_stage(BridgeStage::Receive).into());
                        }
                    };
                    let call = BuildReceiveTask::new()
                        .run(BuildReceiveInput {
                            profile,
                            message: &proof.raw_message,
                            attestation: &proof.attestation,
                        })
                        .into_result()
                        .map_err(|error| evm_error(error, BridgeStage::Receive))?;
                    evm_plan_and_receipt(
                        deps,
                        chain,
                        profile,
                        &from,
                        &call,
                        step,
                        digest,
                        Some(proof.message_id),
                        step_account,
                        now,
                    )
                }
                BridgeChain::SolanaMainnetBeta => solana_compiled_receive(
                    deps,
                    record,
                    step_account,
                    &proof.raw_message,
                    &proof.attestation,
                    proof.message_id,
                    digest,
                    now,
                )
                .map_err(SimulationFailure::from),
            }
        }
    }
}

fn reverted_receipt(
    step: BridgeWriteStep,
    digest: BridgeDigest,
    message_id: Option<MessageId>,
    slot: Slot,
) -> Result<BridgeSimulationReceipt, BridgeError> {
    let message_digest = match step {
        BridgeWriteStep::Approve => None,
        BridgeWriteStep::Burn | BridgeWriteStep::Receive => {
            Some(MessageDigest::from_bytes([0u8; 32]))
        }
    };
    let result = SimulationResult::reverted("step simulation failed")
        .map_err(|_| unsupported_stage(BridgeStage::Simulate))?;
    BridgeSimulationReceipt::new(
        step,
        digest,
        message_digest,
        message_id,
        Slot(slot.get().max(1)),
        result,
        Vec::new(),
    )
    .map_err(|_| unsupported_stage(BridgeStage::Simulate))
}

fn simulation_failure_step(
    task: &mut BridgeTransferTask,
    failure: SimulationFailure,
    now: Timestamp,
) -> Result<BridgeTaskStep, BridgeError> {
    let step = task.simulation_failed(failure.error, now)?;
    Ok(match (step, failure.diagnostics) {
        (BridgeTaskStep::Terminal(report), Some(diagnostics)) => {
            BridgeTaskStep::Terminal(report.with_diagnostics(Some(diagnostics)))
        }
        (step, _) => step,
    })
}

fn simulate_task(
    deps: &BridgeDependencies<'_>,
    task: &mut BridgeTransferTask,
    record: &BridgeTransferRecord,
    revision: &mut Revision,
    step: BridgeWriteStep,
    step_account: &ChainAccountAddress,
    message_id: Option<MessageId>,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    step_preview_replaceable(deps, record, step, now)?;
    let old_pointer = record_step(record, step).current_preview_digest();
    let next = task.start_simulation(now)?;
    let saved_plan = match next {
        BridgeTaskStep::Terminal(report) => {
            persist_simulation_state_change(deps, task, record, revision)?;
            return Ok(report);
        }
        BridgeTaskStep::NextTask(BridgeTaskRequirement::SimulateStep { .. }) => (),
        BridgeTaskStep::NextTask(_) => return Err(unsupported_stage(BridgeStage::Simulate)),
    };
    let _ = saved_plan;
    let nonce = RuntimeNow::bridge_preview_nonce(now);
    let mut resolved_message_id = message_id;
    let prepared_receive = if step == BridgeWriteStep::Receive {
        match receive_proof_payload(deps, record, now) {
            Ok(proof) => {
                if message_id.is_some_and(|expected| expected != proof.message_id) {
                    let failure = SimulationFailure::from(receive_invalid_attestation(
                        "attested message identity does not match the confirmed receive step",
                    ));
                    let next = simulation_failure_step(task, failure, now)?;
                    if let BridgeTaskStep::Terminal(report) = next {
                        persist_simulation_state_change(deps, task, record, revision)?;
                        return Ok(report);
                    }
                    return Err(unsupported_stage(BridgeStage::Simulate));
                }
                let proof_hex = proof.message_id.to_hex();
                if record.message_id() != Some(proof.message_id)
                    && fact_value(record, "attestedMessageId") != Some(proof_hex.as_str())
                {
                    task.attach_last_known_fact("attestedMessageId", &proof_hex, now)?;
                }
                resolved_message_id = Some(proof.message_id);
                Some(proof)
            }
            Err(failure) => {
                let next = simulation_failure_step(task, failure, now)?;
                if let BridgeTaskStep::Terminal(report) = next {
                    persist_simulation_state_change(deps, task, record, revision)?;
                    return Ok(report);
                }
                return Err(unsupported_stage(BridgeStage::Simulate));
            }
        }
    } else {
        None
    };
    let preview = task.build_preview(resolved_message_id, &nonce, now)?;
    let simulated = build_and_simulate_step(
        deps,
        record,
        step,
        step_account,
        preview.digest(),
        resolved_message_id,
        now,
        None,
        prepared_receive.as_ref(),
    );
    let mut next = match simulated {
        Ok(simulated) => task.simulation_ready(preview, simulated.receipt, now)?,
        Err(failure) => simulation_failure_step(task, failure, now)?,
    };
    if let BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview {
        record: preview_record,
    }) = &next
    {
        let store_result = create_preview_store(deps, preview_record, now);
        match store_result {
            Ok(stored) => {
                let stamped = stamp_record_pointer_revision(task.record(), step, revision.next())?;
                match save_record_cas(deps, revision, stamped) {
                    Ok(()) => {
                        if let Some(old) = old_pointer
                            && old != stored.digest()
                        {
                            supersede_old_preview(deps, old, now);
                        }
                        next = task.preview_stored(stored, now)?;
                    }
                    Err(error) => {
                        let _ = mark_preview_superseded(deps, &stored, now);
                        return Err(error);
                    }
                }
            }
            Err(error) => {
                next = task.preview_store_unavailable(error, now)?;
            }
        }
    }
    match next {
        BridgeTaskStep::Terminal(report) => {
            persist_simulation_state_change(deps, task, record, revision)?;
            Ok(report)
        }
        BridgeTaskStep::NextTask(_) => Err(unsupported_stage(BridgeStage::Store)),
    }
}

fn persist_simulation_state_change(
    deps: &BridgeDependencies<'_>,
    task: &BridgeTransferTask,
    original: &BridgeTransferRecord,
    revision: &mut Revision,
) -> Result<(), BridgeError> {
    let updated = task.record().clone();
    if &updated == original {
        return Ok(());
    }
    let step = task.step_kind();
    let original_pointer = record_step(original, step).current_preview_digest();
    let updated_pointer = record_step(&updated, step).current_preview_digest();
    // A new preview pointer is persisted only after the immutable preview was
    // stored and its CAS succeeded; never persist an unlinked pointer here.
    if original_pointer != updated_pointer {
        return Ok(());
    }
    save_record_cas(deps, revision, updated)
}

fn local_verify_and_artifact(
    deps: &mut BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    step_account: &ChainAccountAddress,
    digest: BridgeDigest,
    plan: &StepPlan,
    identity: &SignerSlotIdentity,
) -> Result<Result<SignatureArtifact, BridgeError>, BridgeError> {
    match plan {
        StepPlan::Evm {
            chain,
            profile,
            transaction,
            unsigned_bytes,
            signing_digest: digest_bytes,
        } => {
            let expected_identity = identity.public_identity();
            let (public_key, address) = match expected_identity {
                SignerSlotPublicIdentity::EvmEcdsa {
                    public_key,
                    address,
                } => (public_key, address),
                _ => {
                    return Err(bridge_error(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "signer slot identity is not EVM ECDSA",
                    ));
                }
            };
            let expected_address = match step_account.address() {
                ChainAddress::Evm(address) => address.clone(),
                ChainAddress::Solana(_) => return Err(unsupported_stage(BridgeStage::Sign)),
            };
            let expected_signer_address = SignerEvmAddress::parse(expected_address.as_str())
                .map_err(|_| {
                    bridge_error(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "expected EVM signer address is invalid",
                    )
                })?;
            if address != &expected_signer_address {
                return Ok(Err(bridge_error(
                    BridgeErrorCode::SignerIdentityMismatch,
                    BridgeStage::Sign,
                    false,
                    "signer EVM address does not match the confirmed payer",
                )));
            }
            let request_id = RuntimeNow::bridge_signer_request_id(&digest.to_hex(), step.as_str());
            let signer_chain_value = signer_chain(*chain);
            let slot = signer_chain_value.key_slot();
            let request = SignMessageRequestV2::new(
                SIGNER_PROTOCOL_VERSION_V2,
                request_id,
                unsigned_bytes.clone(),
                *digest_bytes,
                signer_chain_value,
                slot,
                slot.scheme(),
                slot.capability(),
                expected_identity.clone(),
                format!("bridge {} {}", record.transfer_id().as_str(), step.as_str()),
            )
            .map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Sign,
                    false,
                    "build the EVM sign request",
                )
            })?;
            let signed = match deps.signer.sign_message_v2(&request) {
                Ok(signed) => signed,
                Err(error) => return Ok(Err(error)),
            };
            let signature = match signed.signature() {
                SignerSignature::EvmEcdsa(signature) => signature.clone(),
                _ => {
                    return Ok(Err(bridge_error(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "signer returned a non-EVM signature for an EVM step",
                    )));
                }
            };
            let public_key_bytes = public_key.bytes();
            let signature_bytes = signature.bytes();
            let verified = VerifySignatureTask::new()
                .run(VerifySignatureInput {
                    expected_public_key: &public_key_bytes,
                    expected_address: &expected_address,
                    digest: digest_bytes.bytes(),
                    signature: &signature_bytes,
                })
                .into_result();
            if verified.is_err() {
                return Ok(Err(bridge_error(
                    BridgeErrorCode::InvalidSignature,
                    BridgeStage::Sign,
                    false,
                    "local EVM signature verification failed; zero broadcast",
                )));
            }
            let encoded = EncodeTransactionTask::new()
                .run(EncodeTransactionInput::Signed {
                    transaction,
                    signature: &signature_bytes,
                })
                .into_result()
                .map_err(|error| evm_error(error, BridgeStage::Sign))?;
            let encoded_bytes = encoded.bytes().to_vec();
            let frozen = VerifyAndFreezeTask::new()
                .run(VerifyAndFreezeInput {
                    profile: *profile,
                    bytes: &encoded_bytes,
                })
                .into_result()
                .map_err(|error| evm_error(error, BridgeStage::Sign))?;
            let signed_bytes = frozen.bytes().to_vec();
            let hash = frozen.transaction_hash();
            let tx_identity = BridgeTransactionIdentity::evm(*chain, hash)
                .map_err(|_| unsupported_stage(BridgeStage::Sign))?;
            let bridge_signature = BridgeSignature::new(*chain, signature.bytes().to_vec())
                .map_err(|_| unsupported_stage(BridgeStage::Sign))?;
            Ok(Ok(SignatureArtifact::Evm {
                signed_bytes,
                tx_identity,
                bridge_signature,
            }))
        }
        StepPlan::Solana {
            chain,
            compiled,
            owner_signers,
            event_allocation,
        } => {
            let expected_identity = identity.public_identity();
            let signer_key = match expected_identity {
                SignerSlotPublicIdentity::SolanaEd25519 { public_key } => public_key.clone(),
                _ => {
                    return Err(bridge_error(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "signer slot identity is not Solana Ed25519",
                    ));
                }
            };
            let owner = match step_account.address() {
                ChainAddress::Solana(wallet) => wallet.clone(),
                ChainAddress::Evm(_) => return Err(unsupported_stage(BridgeStage::Sign)),
            };
            if signer_key.bytes() != owner.bytes() {
                return Ok(Err(bridge_error(
                    BridgeErrorCode::SignerIdentityMismatch,
                    BridgeStage::Sign,
                    false,
                    "signer Solana public key does not match the confirmed payer",
                )));
            }
            if owner_signers.is_empty() || owner_signers.len() > 2 || owner_signers[0] != owner {
                return Err(unsupported_stage(BridgeStage::Sign));
            }
            let owner_request_id =
                RuntimeNow::bridge_owner_request_id(&digest.to_hex(), step.as_str());
            let signer_chain_value = signer_chain(*chain);
            let slot = signer_chain_value.key_slot();
            let owner_request = SignMessageRequestV2::new(
                SIGNER_PROTOCOL_VERSION_V2,
                owner_request_id,
                compiled.unsigned_message().bytes().to_vec(),
                compiled.message_digest(),
                signer_chain_value,
                slot,
                slot.scheme(),
                slot.capability(),
                expected_identity.clone(),
                format!("bridge {} {}", record.transfer_id().as_str(), step.as_str()),
            )
            .map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Sign,
                    false,
                    "build the Solana owner sign request",
                )
            })?;
            let owner_signed = match deps.signer.sign_message_v2(&owner_request) {
                Ok(signed) => signed,
                Err(error) => return Ok(Err(error)),
            };
            let owner_signature = match owner_signed.signature() {
                SignerSignature::Ed25519(signature) => *signature,
                _ => {
                    return Ok(Err(bridge_error(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "signer returned a non-Ed25519 signature for a Solana step",
                    )));
                }
            };
            if !matches!(
                uniclaviger_solana_cctp::VerifySignatureTask::new().run(
                    uniclaviger_solana_cctp::VerifySignatureInput {
                        unsigned_message: compiled.unsigned_message(),
                        expected_signer: &owner,
                        signature: &owner_signature,
                    }
                ),
                uniclaviger_solana_cctp::VerifySignatureOutcome::Verified
            ) {
                return Ok(Err(bridge_error(
                    BridgeErrorCode::InvalidSignature,
                    BridgeStage::Sign,
                    false,
                    "local Solana owner signature verification failed; zero broadcast",
                )));
            }
            let mut signatures = vec![CctpSignerSignature {
                signer: owner.clone(),
                signature: owner_signature,
            }];
            let mut event_account_out = None;
            let mut event_signature_out = None;
            let envelope = if owner_signers.len() == 2 {
                let event_account = owner_signers[1].clone();
                let Some(allocation) = event_allocation.as_ref() else {
                    return Ok(Err(bridge_error(
                        BridgeErrorCode::SignerDenied,
                        BridgeStage::Sign,
                        false,
                        "burn event account capability is unavailable; never fall back to the main slot",
                    )));
                };
                let event_request_id =
                    RuntimeNow::bridge_event_request_id(&digest.to_hex(), step.as_str());
                let event_request = SignerSignEventAccountRequest::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    event_request_id,
                    allocation.handle().clone(),
                    record.transfer_id().clone(),
                    BridgeWriteStep::Burn,
                    SignerChain::SolanaMainnetBeta,
                    SignerEventAccountCapability::SolanaBurnEventEd25519,
                    allocation.event_public_key().clone(),
                    compiled.unsigned_message().bytes().to_vec(),
                    compiled.message_digest(),
                )
                .map_err(|_| {
                    bridge_error(
                        BridgeErrorCode::InvalidInput,
                        BridgeStage::Sign,
                        false,
                        "build the event account sign request",
                    )
                })?;
                let event_signed = match deps.signer.sign_event_account_digest(&event_request) {
                    Ok(signed) => signed,
                    Err(error) => return Ok(Err(error)),
                };
                let event_signature = event_signed.signature();
                if !matches!(
                    uniclaviger_solana_cctp::VerifySignatureTask::new().run(
                        uniclaviger_solana_cctp::VerifySignatureInput {
                            unsigned_message: compiled.unsigned_message(),
                            expected_signer: &event_account,
                            signature: &event_signature,
                        }
                    ),
                    uniclaviger_solana_cctp::VerifySignatureOutcome::Verified
                ) {
                    return Ok(Err(bridge_error(
                        BridgeErrorCode::InvalidSignature,
                        BridgeStage::Sign,
                        false,
                        "local Solana event account signature verification failed; zero broadcast",
                    )));
                }
                signatures.push(CctpSignerSignature {
                    signer: event_account.clone(),
                    signature: event_signature,
                });
                let message_account =
                    WalletAddress::parse(MESSAGE_TRANSMITTER_PROGRAM).map_err(|_| {
                        bridge_error(
                            BridgeErrorCode::InvalidInput,
                            BridgeStage::Sign,
                            false,
                            "message transmitter program identity is invalid",
                        )
                    })?;
                let envelope = match AssembleBurnTask::new().run(AssembleBurnInput {
                    unsigned_message: compiled.unsigned_message(),
                    expected_digest: &compiled.message_digest(),
                    owner: &owner,
                    event_account: &event_account,
                    message_account: &message_account,
                    signatures: &signatures,
                }) {
                    AssembleBurnOutcome::Frozen(envelope) => envelope,
                    AssembleBurnOutcome::Rejected(error) => {
                        return Err(bridge_error(
                            error.code(),
                            BridgeStage::Sign,
                            false,
                            "local Solana burn frozen bytes assembly failed; zero broadcast",
                        ));
                    }
                };
                event_account_out = Some(event_account);
                event_signature_out = Some(event_signature);
                envelope
            } else {
                match AssembleReceiveTask::new().run(AssembleReceiveInput {
                    unsigned_message: compiled.unsigned_message(),
                    expected_digest: &compiled.message_digest(),
                    signatures: &signatures,
                }) {
                    AssembleReceiveOutcome::Frozen(envelope) => envelope,
                    AssembleReceiveOutcome::Rejected(_) => {
                        return Ok(Err(bridge_error(
                            BridgeErrorCode::InvalidSignature,
                            BridgeStage::Sign,
                            false,
                            "local Solana signature verification failed; zero broadcast",
                        )));
                    }
                }
            };
            let signed_transaction = SignedTransaction::new(
                envelope.bytes().to_vec(),
                owner_signature,
                compiled.message_digest(),
            )
            .map_err(|_| unsupported_stage(BridgeStage::Sign))?;
            let tx_identity = BridgeTransactionIdentity::solana(owner_signature);
            let bridge_signature = BridgeSignature::new(*chain, owner_signature.bytes().to_vec())
                .map_err(|_| unsupported_stage(BridgeStage::Sign))?;
            Ok(Ok(SignatureArtifact::Solana {
                signed_transaction,
                tx_identity,
                bridge_signature,
                event_account: event_account_out,
                event_signature: event_signature_out,
            }))
        }
    }
}

fn step_plan_event_allocation(plan: &StepPlan) -> Option<&SignerEventAccountAllocation> {
    match plan {
        StepPlan::Solana {
            event_allocation, ..
        } => event_allocation.as_ref(),
        StepPlan::Evm { .. } => None,
    }
}

fn event_artifact_facts(artifact: &SignatureArtifact) -> Vec<(&'static str, String)> {
    match artifact {
        SignatureArtifact::Evm { .. } => Vec::new(),
        SignatureArtifact::Solana {
            signed_transaction,
            event_account,
            event_signature,
            ..
        } => match (event_account, event_signature) {
            (Some(account), Some(signature)) => vec![
                ("eventAccount", account.as_str().to_string()),
                ("eventSignature", signature.to_base58()),
                (
                    "eventAccountDigest",
                    signed_transaction.message_digest().to_hex(),
                ),
            ],
            _ => Vec::new(),
        },
    }
}

fn retire_event_account_for_failure(
    deps: &mut BridgeDependencies<'_>,
    allocation: &SignerEventAccountAllocation,
) -> Result<(), BridgeError> {
    let request = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        allocation.handle().clone(),
        allocation.transfer_id().clone(),
        allocation.step(),
        allocation.chain(),
        allocation.capability(),
        allocation.event_public_key().clone(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "build the event account retirement request",
        )
    })?;
    deps.signer.retire_event_account(&request).map(|_| ())
}

fn signer_chain(chain: BridgeChain) -> SignerChain {
    match chain {
        BridgeChain::EthereumMainnet => SignerChain::EthereumMainnet,
        BridgeChain::ArbitrumOne => SignerChain::ArbitrumOne,
        BridgeChain::SolanaMainnetBeta => SignerChain::SolanaMainnetBeta,
    }
}

fn identity_matches_step(
    identity: &SignerSlotIdentity,
    step_account: &ChainAccountAddress,
) -> bool {
    if identity.unlock_state() != SignerState::Unlocked {
        return false;
    }
    match (identity.public_identity(), step_account.address()) {
        (SignerSlotPublicIdentity::EvmEcdsa { address, .. }, ChainAddress::Evm(expected)) => {
            address.as_str().eq_ignore_ascii_case(expected.as_str())
        }
        (
            SignerSlotPublicIdentity::SolanaEd25519 { public_key },
            ChainAddress::Solana(expected),
        ) => public_key.bytes() == expected.bytes(),
        _ => false,
    }
}

fn submit_precondition_diagnostic(message: &str) -> Option<BridgeSimulationDiagnostics> {
    BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::Precondition,
        None,
        super::sanitize_diagnostic_text(message, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS),
        Vec::new(),
        None,
    )
    .ok()
}

fn broadcast_artifact(
    deps: &BridgeDependencies<'_>,
    _step: BridgeWriteStep,
    artifact: &SignatureArtifact,
) -> BroadcastOutcome {
    match artifact {
        SignatureArtifact::Evm {
            signed_bytes,
            tx_identity,
            ..
        } => {
            let chain = tx_identity.chain();
            let Ok((task, _)) = evm_task(deps, chain) else {
                return BroadcastOutcome::Rejected(
                    bridge_error(
                        BridgeErrorCode::SourceUnavailable,
                        BridgeStage::Submit,
                        true,
                        "retry the same EVM endpoint after the preparation failure",
                    ),
                    submit_precondition_diagnostic("EVM endpoint unavailable for submit"),
                );
            };
            let outcome = task.send_raw_transaction(signed_bytes);
            let diagnostics = bridge_evm_diagnostics(&outcome);
            let result_class = outcome.result_class;
            let error = outcome.error;
            match result_class {
                EvmResultClass::Complete => match outcome.result {
                    Some(hash) => match BridgeTransactionIdentity::evm(chain, hash) {
                        Ok(tx) => BroadcastOutcome::Accepted(tx),
                        Err(_) => BroadcastOutcome::Ambiguous(
                            BridgeTransferIdentityHolder(
                                tx_identity.clone(),
                                bridge_error(
                                    BridgeErrorCode::SubmitUnknown,
                                    BridgeStage::Submit,
                                    true,
                                    "query the submitted transaction status; never re-burn",
                                ),
                            ),
                            diagnostics,
                        ),
                    },
                    None => BroadcastOutcome::Ambiguous(
                        BridgeTransferIdentityHolder(
                            tx_identity.clone(),
                            bridge_error(
                                BridgeErrorCode::SubmitUnknown,
                                BridgeStage::Submit,
                                true,
                                "query the submitted transaction status; never re-burn",
                            ),
                        ),
                        diagnostics,
                    ),
                },
                EvmResultClass::JsonRpcError
                | EvmResultClass::InvalidRequest
                | EvmResultClass::Refused
                | EvmResultClass::HttpRejected
                | EvmResultClass::UnsupportedNetwork
                | EvmResultClass::ProfileMismatch
                | EvmResultClass::EndpointRejected
                | EvmResultClass::EndpointProfileMismatch
                | EvmResultClass::WrongNetwork => BroadcastOutcome::Rejected(
                    error
                        .map(|error| evm_error(error, BridgeStage::Submit))
                        .unwrap_or_else(|| {
                            bridge_error(
                                BridgeErrorCode::SubmitRejected,
                                BridgeStage::Submit,
                                false,
                                "fix the EVM broadcast rejection before retrying",
                            )
                        }),
                    diagnostics,
                ),
                _ => BroadcastOutcome::Ambiguous(
                    BridgeTransferIdentityHolder(
                        tx_identity.clone(),
                        bridge_error(
                            BridgeErrorCode::SubmitUnknown,
                            BridgeStage::Submit,
                            true,
                            "query the submitted transaction status; never re-burn",
                        ),
                    ),
                    diagnostics,
                ),
            }
        }
        SignatureArtifact::Solana {
            signed_transaction,
            tx_identity,
            ..
        } => {
            let Ok(config) = solana_tx_config(deps) else {
                return BroadcastOutcome::Rejected(
                    bridge_error(
                        BridgeErrorCode::InvalidInput,
                        BridgeStage::Submit,
                        false,
                        "fix the Solana endpoint",
                    ),
                    submit_precondition_diagnostic("Solana endpoint is invalid for submit"),
                );
            };
            let mut task = TxSubmitTask::new(deps.solana_transport, &config);
            let outcome = task.send_transaction(signed_transaction);
            let diagnostics = bridge_submit_solana_diagnostics(&outcome);
            let error = outcome.error;
            match outcome.result {
                Some(
                    SendOutcome::Accepted { signature }
                    | SendOutcome::DuplicateAccepted { signature },
                ) => BroadcastOutcome::Accepted(BridgeTransactionIdentity::solana(signature)),
                Some(SendOutcome::Rejected { code }) => {
                    BroadcastOutcome::Rejected(bridge_error_owned_code(code), diagnostics)
                }
                None => match error {
                    Some(error @ uniclaviger_tx_submit::TxSubmitError::JsonRpcError { .. }) => {
                        BroadcastOutcome::Rejected(
                            tx_error(error, BridgeStage::Submit),
                            diagnostics,
                        )
                    }
                    Some(error) => BroadcastOutcome::Ambiguous(
                        BridgeTransferIdentityHolder(
                            tx_identity.clone(),
                            tx_error(error, BridgeStage::Submit),
                        ),
                        diagnostics,
                    ),
                    None => BroadcastOutcome::Ambiguous(
                        BridgeTransferIdentityHolder(
                            tx_identity.clone(),
                            bridge_error(
                                BridgeErrorCode::SubmitUnknown,
                                BridgeStage::Submit,
                                true,
                                "query the submitted transaction status; never re-burn",
                            ),
                        ),
                        diagnostics,
                    ),
                },
            }
        }
    }
}

fn bridge_error_owned_code(code: uniclaviger_data::write::WriteErrorCode) -> BridgeError {
    let mapped = match code {
        uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch => {
            BridgeErrorCode::InvalidSignature
        }
        uniclaviger_data::write::WriteErrorCode::SignerDenied => BridgeErrorCode::SignerDenied,
        uniclaviger_data::write::WriteErrorCode::SignerLocked => BridgeErrorCode::SignerLocked,
        _ => BridgeErrorCode::SubmitRejected,
    };
    bridge_error(
        mapped,
        BridgeStage::Submit,
        false,
        "fix the rejected Solana broadcast before retrying",
    )
}

fn solana_confirmed_burn_facts(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
) -> Option<(MessageId, VerifiedTransferFacts)> {
    let event_key = fact_value(record, "eventAccount")
        .and_then(|text| WalletAddress::parse(text).ok())
        .unwrap_or_else(|| RuntimeNow::event_account_for_transfer(record.transfer_id()));
    let account = read_solana_account(deps, &event_key).ok()?;
    if !account.exists {
        return None;
    }
    if account.data.is_none() {
        return None;
    }
    let event = match ExtractSentTask::new().run(ExtractSentInput::Account { account: &account }) {
        ExtractSentOutcome::Event(event) => event,
        _ => return None,
    };
    let raw = event.message;
    let message_id = MessageId::from_bytes(uniclaviger_evm::keccak256(&raw)).ok()?;
    let amount = UsdcAmount::new(event.parsed.amount_base_units).ok()?;
    let verified = VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        native_usdc_asset(record.route().source()),
        amount,
        record.recipient().clone(),
    )
    .ok()?;
    if verified != record_verified_expected(record) {
        return None;
    }
    Some((message_id, verified))
}

fn record_verified_expected(record: &BridgeTransferRecord) -> VerifiedTransferFacts {
    VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        native_usdc_asset(record.route().source()),
        record.amount(),
        record.recipient().clone(),
    )
    .expect("record facts are checked")
}

pub(crate) fn verify_solana_attested_template(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    message_id: MessageId,
    canonical_raw: &[u8],
) -> Result<(), BridgeError> {
    let computed = MessageId::from_bytes(uniclaviger_evm::keccak256(canonical_raw))
        .map_err(|_| unsupported_stage(BridgeStage::Status))?;
    if computed != message_id {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message identity does not match the attested message bytes",
        ));
    }
    let expectation = BurnMessageExpectation {
        route: record.route(),
        asset: native_usdc_asset(record.route().source()),
        amount: record.amount(),
        recipient: record.recipient().clone(),
        expected_message_id: Some(message_id),
        expected_payer: Some(record.payer().clone()),
    };
    let decoded = CctpMessageTask::new().decode_and_bind(canonical_raw, &expectation);
    if decoded.message.is_none() {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message does not bind the recorded transfer facts",
        ));
    }
    let Some(event_key) =
        fact_value(record, "eventAccount").and_then(|text| WalletAddress::parse(text).ok())
    else {
        // A record reconstructed from a source transaction can bind the
        // canonical attested message directly to all route/amount/recipient/
        // payer facts without a retained event-account fact.
        return Ok(());
    };
    let account = read_solana_account(deps, &event_key)?;
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Status,
            false,
            "source event account is unavailable for attested message binding",
        ));
    }
    if account.data.is_none() {
        return Err(bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Status,
            false,
            "source event account data is unavailable for attested message binding",
        ));
    }
    let event = match ExtractSentTask::new().run(ExtractSentInput::Account { account: &account }) {
        ExtractSentOutcome::Event(event) => event,
        ExtractSentOutcome::Rejected(error) => {
            return Err(bridge_error(
                error.code(),
                BridgeStage::Status,
                false,
                "decode the source MessageSent event account",
            ));
        }
        _ => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Status,
                false,
                "decode the source MessageSent event account",
            ));
        }
    };
    if MatchEventTemplateTask::new().run(MatchEventTemplateInput {
        canonical: canonical_raw,
        event: &event.message,
    }) != MatchEventTemplateOutcome::Matched
    {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message does not match the source event message template",
        ));
    }
    Ok(())
}

fn evm_confirmed_burn_facts(
    profile: &'static EvmProfile,
    record: &BridgeTransferRecord,
    receipt: &uniclaviger_evm::EvmReceipt,
) -> Result<(MessageId, VerifiedTransferFacts), BridgeError> {
    let event = ExtractBurnTask::new()
        .run(ExtractBurnInput { profile, receipt })
        .into_result()
        .map_err(|error| evm_error(error, BridgeStage::Submit))?;
    let raw = event.message().to_vec();
    let message_id = MessageId::from_bytes(uniclaviger_evm::keccak256(&raw))
        .map_err(|_| unsupported_stage(BridgeStage::Submit))?;
    let expected = record_verified_expected(record);
    let expectation = BurnMessageExpectation {
        route: record.route(),
        asset: native_usdc_asset(record.route().source()),
        amount: record.amount(),
        recipient: record.recipient().clone(),
        expected_message_id: Some(message_id),
        expected_payer: Some(record.payer().clone()),
    };
    let decoded = CctpMessageTask::new().decode_and_bind(&raw, &expectation);
    if decoded.message.is_none() {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Submit,
            false,
            "source burn event does not bind the confirmed transfer fields",
        ));
    }
    Ok((message_id, expected))
}

fn poll_step_status(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    tx: &BridgeTransactionIdentity,
) -> StatusObservation {
    match (record.route(), step, tx.kind()) {
        (
            route,
            BridgeWriteStep::Approve | BridgeWriteStep::Burn | BridgeWriteStep::Receive,
            BridgeTransactionKind::EvmHash(hash),
        ) => {
            let chain = tx.chain();
            let Ok((task, profile)) = read_receipt_task(deps, chain) else {
                return StatusObservation {
                    kind: StepOutcomeKind::Unknown,
                    message_id: None,
                    verified: None,
                    error: Some(bridge_error(
                        BridgeErrorCode::SourceUnavailable,
                        BridgeStage::Status,
                        true,
                        "re-read the submitted transaction status from the same endpoint",
                    )),
                };
            };
            let outcome = task.run(&hash);
            match outcome.result_class {
                EvmResultClass::Complete => match outcome.result {
                    Some(receipt)
                        if receipt.status() == uniclaviger_evm::ReceiptStatus::Success =>
                    {
                        let (message_id, verified) = if step == BridgeWriteStep::Burn {
                            match evm_confirmed_burn_facts(profile, record, &receipt) {
                                Ok((id, facts)) => (Some(id), Some(facts)),
                                Err(_) => (None, None),
                            }
                        } else {
                            (None, None)
                        };
                        StatusObservation {
                            kind: StepOutcomeKind::Confirmed,
                            message_id,
                            verified,
                            error: None,
                        }
                    }
                    Some(_) => StatusObservation {
                        kind: StepOutcomeKind::Failed,
                        message_id: None,
                        verified: None,
                        error: Some(bridge_error(
                            BridgeErrorCode::SimulationFailed,
                            BridgeStage::Submit,
                            false,
                            "the submitted EVM transaction reverted on-chain",
                        )),
                    },
                    None => StatusObservation {
                        kind: StepOutcomeKind::Unknown,
                        message_id: None,
                        verified: None,
                        error: Some(bridge_error(
                            BridgeErrorCode::SubmitUnknown,
                            BridgeStage::Submit,
                            true,
                            "query the EVM receipt again; never re-burn",
                        )),
                    },
                },
                EvmResultClass::JsonRpcError => {
                    let error = outcome
                        .error
                        .map(|error| evm_error(error, BridgeStage::Status));
                    if error
                        .as_ref()
                        .is_some_and(|error| error.code() == BridgeErrorCode::SubmitUnknown)
                    {
                        StatusObservation {
                            kind: StepOutcomeKind::Pending,
                            message_id: None,
                            verified: None,
                            error: None,
                        }
                    } else {
                        StatusObservation {
                            kind: StepOutcomeKind::Pending,
                            message_id: None,
                            verified: None,
                            error: None,
                        }
                    }
                }
                EvmResultClass::TimedOut
                | EvmResultClass::ConnectionFailed
                | EvmResultClass::ConnectionReset
                | EvmResultClass::RateLimited
                | EvmResultClass::ServerError
                | EvmResultClass::MalformedResponse => StatusObservation {
                    kind: StepOutcomeKind::Pending,
                    message_id: None,
                    verified: None,
                    error: None,
                },
                _ => StatusObservation {
                    kind: StepOutcomeKind::Unknown,
                    message_id: None,
                    verified: None,
                    error: outcome
                        .error
                        .map(|error| evm_error(error, BridgeStage::Status)),
                },
            }
        }
        (_, _, BridgeTransactionKind::SolanaSignature(signature)) => {
            let Ok(config) = solana_tx_config(deps) else {
                return StatusObservation {
                    kind: StepOutcomeKind::Unknown,
                    message_id: None,
                    verified: None,
                    error: Some(bridge_error(
                        BridgeErrorCode::SourceUnavailable,
                        BridgeStage::Status,
                        true,
                        "fix the Solana endpoint status query",
                    )),
                };
            };
            let task = TxSubmitTask::new(deps.solana_transport, &config);
            let outcome = task.get_signature_statuses(&[*signature]);
            match outcome
                .result
                .and_then(|statuses: SignatureStatuses| statuses.statuses.into_iter().next())
            {
                Some(SignatureStatus::Confirmed { .. } | SignatureStatus::Finalized { .. }) => {
                    let (message_id, verified) = if step == BridgeWriteStep::Burn {
                        solana_confirmed_burn_facts(deps, record)
                            .map(|(id, facts)| (Some(id), Some(facts)))
                            .unwrap_or((None, None))
                    } else {
                        (None, None)
                    };
                    StatusObservation {
                        kind: StepOutcomeKind::Confirmed,
                        message_id,
                        verified,
                        error: None,
                    }
                }
                Some(SignatureStatus::Failed { .. }) => StatusObservation {
                    kind: StepOutcomeKind::Failed,
                    message_id: None,
                    verified: None,
                    error: Some(bridge_error(
                        BridgeErrorCode::SimulationFailed,
                        BridgeStage::Submit,
                        false,
                        "the submitted Solana transaction failed on-chain",
                    )),
                },
                Some(SignatureStatus::Processed { .. } | SignatureStatus::NotFound) => {
                    StatusObservation {
                        kind: StepOutcomeKind::Pending,
                        message_id: None,
                        verified: None,
                        error: None,
                    }
                }
                Some(SignatureStatus::Unknown { .. }) | None => StatusObservation {
                    kind: StepOutcomeKind::Unknown,
                    message_id: None,
                    verified: None,
                    error: outcome
                        .error
                        .map(|error| tx_error(error, BridgeStage::Status))
                        .or_else(|| {
                            Some(bridge_error(
                                BridgeErrorCode::SubmitUnknown,
                                BridgeStage::Submit,
                                true,
                                "query the Solana signature status again; never re-sign or re-burn",
                            ))
                        }),
                },
            }
        }
        _ => StatusObservation {
            kind: StepOutcomeKind::Unknown,
            message_id: None,
            verified: None,
            error: Some(unsupported_stage(BridgeStage::Status)),
        },
    }
}

fn fail_preview_load(
    task: &mut BridgeTransferTask,
    record: &BridgeTransferRecord,
    digest: BridgeDigest,
    now: Timestamp,
) -> Result<BridgeTaskStep, BridgeError> {
    let step = task.step_kind();
    let message_id = match step {
        BridgeWriteStep::Approve => None,
        BridgeWriteStep::Burn => Some(RuntimeNow::simulated_burn_message_id(
            record.transfer_id(),
            record.amount(),
            record.mode(),
            record.fee_bound(),
        )),
        BridgeWriteStep::Receive => effective_message_id(record),
    };
    let expires = Timestamp::from_millis(now.as_millis().saturating_add(BRIDGE_PREVIEW_TTL_MILLIS));
    let placeholder = BridgePreviewRecord::new(
        digest,
        record.transfer_id().clone(),
        record.source_request_id().clone(),
        step,
        record.route(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        record.recipient().clone(),
        message_id,
        vec![0u8],
        "missing",
        now,
        expires,
        Revision::INITIAL,
        BridgePreviewState::Available,
    )
    .map_err(|_| unsupported_stage(BridgeStage::Confirm))?;
    task.load_preview(placeholder, now)
}

fn execute_step(
    deps: &mut BridgeDependencies<'_>,
    existing: &BridgeTransferRecord,
    revision: &mut Revision,
    step: BridgeWriteStep,
    step_account: &ChainAccountAddress,
    digest: BridgeDigest,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let step_record = record_step(existing, step);
    let stale_pointer = step_record.state() == BridgeStepState::Simulated
        && step_record
            .current_preview_digest()
            .is_some_and(|current| current != digest);
    if stale_pointer && step_preview_replaceable(deps, existing, step, now).is_ok() {
        // Execute with an old digest: re-read and re-simulate within this
        // controlled flow, persist the fresh immutable preview and CAS-move
        // the current pointer, then stop with needs-preview. The new preview
        // is not user consent: this invocation never signs or broadcasts.
        let message_id = match step {
            BridgeWriteStep::Approve => None,
            BridgeWriteStep::Burn => Some(RuntimeNow::simulated_burn_message_id(
                existing.transfer_id(),
                existing.amount(),
                existing.mode(),
                existing.fee_bound(),
            )),
            BridgeWriteStep::Receive => effective_message_id(existing),
        };
        let mut task = BridgeTransferTask::new(
            existing.clone(),
            step,
            step_account.clone(),
            BridgeRequestMode::Simulate,
            BridgeExecutionAuthority::Disabled,
        )
        .map_err(|error| {
            bridge_error(
                error.code(),
                error.stage(),
                error.retryable(),
                "the transfer step cannot be re-simulated from this record",
            )
        })?;
        let fresh = simulate_task(
            deps,
            &mut task,
            existing,
            revision,
            step,
            step_account,
            message_id,
            now,
        )?;
        return reissued_preview_report(fresh, digest);
    }
    let task = BridgeTransferTask::new(
        existing.clone(),
        step,
        step_account.clone(),
        BridgeRequestMode::Execute(digest),
        BridgeExecutionAuthority::ExplicitlyAuthorized,
    )
    .map_err(|error| {
        bridge_error(
            error.code(),
            error.stage(),
            error.retryable(),
            "execution requires an explicitly simulated preview",
        )
    })?;
    execute_task(
        deps,
        task,
        existing,
        revision,
        step,
        step_account,
        digest,
        now,
    )
}

fn reissued_preview_report(
    fresh: BridgeReport,
    old_digest: BridgeDigest,
) -> Result<BridgeReport, BridgeError> {
    let next_step = fresh.next_step();
    BridgeReport::new(
        fresh.command(),
        BridgeStepResult::NeedsPreview,
        SubmittedState::False,
        fresh.transfer_status(),
        fresh.transfer_id().cloned(),
        fresh.route(),
        fresh.mode(),
        fresh.amount(),
        fresh.quote().cloned(),
        fresh.source_tx().cloned(),
        fresh.destination_tx().cloned(),
        fresh.message_id(),
        fresh.attestation().cloned(),
        fresh.confirmation_digest(),
        fresh.expires_at(),
        next_step,
        Some(bridge_error(
            BridgeErrorCode::ConfirmationDigestMismatch,
            BridgeStage::Confirm,
            false,
            "the old confirmation digest is stale; confirm the newly simulated preview digest before executing",
        )),
        fresh.warnings().to_vec(),
        fresh.missing_reasons().to_vec(),
        fresh.observed_at(),
    )
    .map(|report| {
        let _ = old_digest;
        report
    })
    .map_err(|_| unsupported_stage(BridgeStage::Confirm))
}

fn execute_task(
    deps: &mut BridgeDependencies<'_>,
    mut task: BridgeTransferTask,
    record: &BridgeTransferRecord,
    revision: &mut Revision,
    step: BridgeWriteStep,
    step_account: &ChainAccountAddress,
    digest: BridgeDigest,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let mut next = task.start_execution(now)?;
    let mut plan: Option<StepPlan> = None;
    let mut identity: Option<SignerSlotIdentity> = None;
    let mut preview_revision: Option<Revision> = None;
    let mut preview_message_id: Option<MessageId> = None;
    let mut artifact: Option<SignatureArtifact> = None;
    let mut prechecked_identity: Option<SignerSlotIdentity> = None;
    let runtime = RuntimeNow::new(deps.clock);
    loop {
        match next {
            BridgeTaskStep::Terminal(report) => {
                let updated = task.record().clone();
                if &updated != record {
                    save_record_cas(deps, revision, updated)?;
                }
                return Ok(report);
            }
            BridgeTaskStep::NextTask(requirement) => {
                // One logical requirement event reads the runtime clock once.
                // Status polling owns its observation sampling point after
                // the bounded poll loop; every other requirement samples at
                // the requirement boundary before dispatch.
                let status_observation = match &requirement {
                    BridgeTaskRequirement::CheckStepStatus { step: cstep, tx } => {
                        let mut attempts = 0usize;
                        Some(loop {
                            let observed = poll_step_status(deps, task.record(), *cstep, tx);
                            if observed.kind != StepOutcomeKind::Pending {
                                break observed;
                            }
                            attempts += 1;
                            if attempts >= deps.config.status_max_attempts {
                                break StatusObservation {
                                    kind: StepOutcomeKind::Unknown,
                                    message_id: None,
                                    verified: None,
                                    error: Some(bridge_error(
                                        BridgeErrorCode::SubmitUnknown,
                                        BridgeStage::Submit,
                                        true,
                                        "query the submitted transaction status later; never re-burn",
                                    )),
                                };
                            }
                            deps.sleeper.sleep(deps.config.status_poll_interval);
                        })
                    }
                    _ => None,
                };
                let current_now = runtime.now().max(now);
                match requirement {
                    BridgeTaskRequirement::LoadPreview { digest: pd } => {
                        match load_preview_store(deps, pd, current_now) {
                            Ok(preview) => {
                                preview_message_id = preview.message_id();
                                preview_revision = Some(preview.revision());
                                next = task.load_preview(preview, current_now)?;
                            }
                            Err(_) => {
                                let current_record = task.record().clone();
                                next =
                                    fail_preview_load(&mut task, &current_record, pd, current_now)?;
                            }
                        }
                    }
                    BridgeTaskRequirement::ResimulateStep {
                        step: rstep,
                        digest: rdigest,
                    } => {
                        let expected_message_id = preview_message_id.or_else(|| match rstep {
                            BridgeWriteStep::Approve => None,
                            BridgeWriteStep::Burn => Some(RuntimeNow::simulated_burn_message_id(
                                task.record().transfer_id(),
                                task.record().amount(),
                                task.record().mode(),
                                task.record().fee_bound(),
                            )),
                            BridgeWriteStep::Receive => effective_message_id(task.record()),
                        });
                        let needs_event_account = rstep == BridgeWriteStep::Burn
                            && task.record().route().source() == BridgeChain::SolanaMainnetBeta;
                        prechecked_identity = None;
                        let allocation = if needs_event_account {
                            let slot = signer_chain(BridgeChain::SolanaMainnetBeta).key_slot();
                            let main_identity = deps.signer.slot_identity(slot)?;
                            if main_identity.unlock_state() != SignerState::Unlocked {
                                return Err(bridge_error(
                                    BridgeErrorCode::SignerLocked,
                                    BridgeStage::Sign,
                                    false,
                                    "unlock the Solana main slot separately before allocating an event account",
                                ));
                            }
                            if !identity_matches_step(&main_identity, step_account) {
                                return Err(bridge_error(
                                    BridgeErrorCode::SignerIdentityMismatch,
                                    BridgeStage::Sign,
                                    false,
                                    "Solana main slot must match the confirmed payer before allocating an event account",
                                ));
                            }
                            prechecked_identity = Some(main_identity);
                            let allocation_request = SignerAllocateEventAccountRequest::new(
                                SIGNER_PROTOCOL_VERSION_V2,
                                task.record().transfer_id().clone(),
                                BridgeWriteStep::Burn,
                                SignerChain::SolanaMainnetBeta,
                                SignerEventAccountCapability::SolanaBurnEventEd25519,
                            )
                            .map_err(|_| {
                                bridge_error(
                                    BridgeErrorCode::InvalidInput,
                                    BridgeStage::Sign,
                                    false,
                                    "build the event account allocation request",
                                )
                            })?;
                            Some(deps.signer.allocate_event_account(&allocation_request)?)
                        } else {
                            None
                        };
                        let simulated = build_and_simulate_step(
                            deps,
                            task.record(),
                            rstep,
                            step_account,
                            rdigest,
                            expected_message_id,
                            current_now,
                            allocation.as_ref(),
                            None,
                        );
                        match simulated {
                            Ok(simulated) => {
                                if rstep == BridgeWriteStep::Receive
                                    && let Some(id) = simulated.receipt.message_id()
                                {
                                    let proof_hex = id.to_hex();
                                    if task.record().message_id() != Some(id)
                                        && fact_value(task.record(), "attestedMessageId")
                                            != Some(proof_hex.as_str())
                                    {
                                        task.attach_last_known_fact(
                                            "attestedMessageId",
                                            &proof_hex,
                                            current_now,
                                        )?;
                                    }
                                }
                                next = task.resimulation_ready(simulated.receipt, current_now)?;
                                if matches!(
                                    next,
                                    BridgeTaskStep::NextTask(
                                        BridgeTaskRequirement::CheckSignerIdentity { .. }
                                    )
                                ) {
                                    plan = Some(simulated.plan);
                                }
                            }
                            Err(failure) => {
                                let diagnostics = failure.diagnostics;
                                let slot = Slot(
                                    u64::try_from(current_now.as_millis()).unwrap_or(1).max(1),
                                );
                                let receipt =
                                    reverted_receipt(rstep, rdigest, expected_message_id, slot)?;
                                next = task.resimulation_ready(receipt, current_now)?;
                                if let BridgeTaskStep::Terminal(report) = next {
                                    let report = if report.step_result()
                                        == BridgeStepResult::SimulationFailed
                                    {
                                        report.with_diagnostics(diagnostics)
                                    } else {
                                        report
                                    };
                                    next = BridgeTaskStep::Terminal(report);
                                }
                            }
                        }
                    }
                    BridgeTaskRequirement::CheckSignerIdentity { slot, .. } => {
                        let cached = prechecked_identity.take();
                        let verified = match cached {
                            Some(found) => {
                                if identity_matches_step(&found, step_account) {
                                    identity = Some(found);
                                    true
                                } else {
                                    false
                                }
                            }
                            None => match deps.signer.slot_identity(slot) {
                                Ok(found) => {
                                    if identity_matches_step(&found, step_account) {
                                        identity = Some(found);
                                        true
                                    } else {
                                        false
                                    }
                                }
                                Err(_) => false,
                            },
                        };
                        next = if verified {
                            task.identity_verified(current_now)?
                        } else {
                            task.identity_mismatch(current_now)?
                        };
                    }
                    BridgeTaskRequirement::ClaimPreview {
                        digest: pd,
                        expected_revision,
                    } => {
                        let claimed = claim_preview_store(deps, pd, expected_revision, current_now);
                        match claimed {
                            Ok(claimed) => {
                                preview_revision = Some(claimed.revision());
                                next = task.claim_preview(true, current_now)?;
                                let updated = task.record().clone();
                                save_record_cas(deps, revision, updated)?;
                            }
                            Err(_) => {
                                next = task.claim_preview(false, current_now)?;
                            }
                        }
                    }
                    BridgeTaskRequirement::SignStep {
                        step: sstep,
                        digest: sdigest,
                        chain,
                        slot,
                        scheme,
                    } => {
                        let _ = (chain, slot, scheme);
                        let Some(current_plan) = plan.as_ref() else {
                            next = task.signer_rejected(
                                bridge_error(
                                    BridgeErrorCode::SimulationFailed,
                                    BridgeStage::Sign,
                                    false,
                                    "re-simulate the step before signing",
                                ),
                                current_now,
                            )?;
                            continue;
                        };
                        let Some(current_identity) = identity.as_ref() else {
                            next = task.identity_mismatch(current_now)?;
                            continue;
                        };
                        let attempt = local_verify_and_artifact(
                            deps,
                            task.record(),
                            sstep,
                            step_account,
                            sdigest,
                            current_plan,
                            current_identity,
                        )?;
                        match attempt {
                            Ok(found) => {
                                for (fact_key, fact_value) in event_artifact_facts(&found) {
                                    task.attach_last_known_fact(
                                        fact_key,
                                        &fact_value,
                                        current_now,
                                    )?;
                                }
                                artifact = Some(found);
                                next = task.signature_verified(current_now)?;
                            }
                            Err(error) if error.code() == BridgeErrorCode::InvalidSignature => {
                                if let Some(rev) = preview_revision {
                                    if let Ok(closed) = record_preview_outcome(
                                        deps,
                                        sdigest,
                                        rev,
                                        BridgePreviewOutcome::Failed,
                                        current_now,
                                    ) {
                                        preview_revision = Some(closed.revision());
                                    }
                                }
                                next = task.signature_invalid(current_now)?;
                            }
                            Err(error) => {
                                if let Some(rev) = preview_revision {
                                    if let Ok(closed) = record_preview_outcome(
                                        deps,
                                        sdigest,
                                        rev,
                                        BridgePreviewOutcome::Failed,
                                        current_now,
                                    ) {
                                        preview_revision = Some(closed.revision());
                                    }
                                }
                                next = task.signer_rejected(error, current_now)?;
                            }
                        }
                    }
                    BridgeTaskRequirement::PersistFrozenSignature { digest: pd, .. } => {
                        let Some(found) = artifact.as_ref() else {
                            return Err(unsupported_stage(BridgeStage::Store));
                        };
                        let bridge_signature = match found {
                            SignatureArtifact::Evm {
                                bridge_signature, ..
                            }
                            | SignatureArtifact::Solana {
                                bridge_signature, ..
                            } => bridge_signature.clone(),
                        };
                        let Some(rev) = preview_revision else {
                            return Err(unsupported_stage(BridgeStage::Store));
                        };
                        let signed_record = record_preview_signature(
                            deps,
                            pd,
                            rev,
                            bridge_signature.clone(),
                            BridgePreviewSignatureStage::SignedVerified,
                            current_now,
                        )?;
                        preview_revision = Some(signed_record.revision());
                        next = task.frozen(current_now)?;
                        if matches!(
                            next,
                            BridgeTaskStep::NextTask(BridgeTaskRequirement::BroadcastFrozen { .. })
                        ) {
                            let frozen_record = record_preview_signature(
                                deps,
                                pd,
                                preview_revision.unwrap(),
                                bridge_signature,
                                BridgePreviewSignatureStage::Frozen,
                                current_now,
                            )?;
                            preview_revision = Some(frozen_record.revision());
                        }
                    }
                    BridgeTaskRequirement::BroadcastFrozen {
                        step: bstep,
                        digest: pd,
                    } => {
                        let Some(found) = artifact.as_ref() else {
                            return Err(unsupported_stage(BridgeStage::Submit));
                        };
                        match broadcast_artifact(deps, bstep, found) {
                            BroadcastOutcome::Accepted(tx) => {
                                let sig = match found {
                                    SignatureArtifact::Evm {
                                        bridge_signature, ..
                                    }
                                    | SignatureArtifact::Solana {
                                        bridge_signature, ..
                                    } => bridge_signature.clone(),
                                };
                                let rev = preview_revision
                                    .ok_or_else(|| unsupported_stage(BridgeStage::Submit))?;
                                let submitted = record_preview_signature(
                                    deps,
                                    pd,
                                    rev,
                                    sig,
                                    BridgePreviewSignatureStage::Submitted,
                                    current_now,
                                )?;
                                preview_revision = Some(submitted.revision());
                                next = task.broadcast_accepted(tx, current_now)?;
                            }
                            BroadcastOutcome::Rejected(error, diagnostics) => {
                                let rev = preview_revision
                                    .ok_or_else(|| unsupported_stage(BridgeStage::Submit))?;
                                let closed = record_preview_outcome(
                                    deps,
                                    pd,
                                    rev,
                                    BridgePreviewOutcome::Failed,
                                    current_now,
                                )?;
                                preview_revision = Some(closed.revision());
                                if bstep == BridgeWriteStep::Burn
                                    && task.record().route().source()
                                        == BridgeChain::SolanaMainnetBeta
                                    && let Some(allocation) =
                                        plan.as_ref().and_then(step_plan_event_allocation)
                                {
                                    let _ = retire_event_account_for_failure(deps, allocation);
                                }
                                next = task.broadcast_rejected(error, current_now)?;
                                if let BridgeTaskStep::Terminal(report) = next {
                                    next = BridgeTaskStep::Terminal(
                                        report.with_diagnostics(diagnostics),
                                    );
                                }
                            }
                            BroadcastOutcome::Ambiguous(holder, diagnostics) => {
                                let rev = preview_revision
                                    .ok_or_else(|| unsupported_stage(BridgeStage::Submit))?;
                                let closed = record_preview_outcome(
                                    deps,
                                    pd,
                                    rev,
                                    BridgePreviewOutcome::Unknown,
                                    current_now,
                                )?;
                                preview_revision = Some(closed.revision());
                                next = task.broadcast_ambiguous(holder.0, current_now)?;
                                if let BridgeTaskStep::Terminal(report) = next {
                                    next = BridgeTaskStep::Terminal(
                                        report.with_diagnostics(diagnostics),
                                    );
                                }
                            }
                        }
                    }
                    BridgeTaskRequirement::CheckStepStatus { step: _, tx } => {
                        let observation = status_observation
                            .expect("CheckStepStatus polls before reading the runtime clock");
                        match observation.kind {
                            StepOutcomeKind::Confirmed => {
                                if let (Some(rev), Some(pd)) =
                                    (preview_revision, find_digest(&tx, &task))
                                {
                                    let closed = record_preview_outcome(
                                        deps,
                                        pd,
                                        rev,
                                        BridgePreviewOutcome::Confirmed { tx: tx.clone() },
                                        current_now,
                                    )?;
                                    preview_revision = Some(closed.revision());
                                }
                                next = task.status_confirmed(
                                    tx,
                                    observation.message_id,
                                    observation.verified,
                                    current_now,
                                )?;
                            }
                            StepOutcomeKind::Failed => {
                                if let (Some(rev), Some(pd)) =
                                    (preview_revision, preview_digest_from_record(&task))
                                {
                                    let closed = record_preview_outcome(
                                        deps,
                                        pd,
                                        rev,
                                        BridgePreviewOutcome::Failed,
                                        current_now,
                                    )?;
                                    preview_revision = Some(closed.revision());
                                }
                                next = task.status_failed(
                                    observation.error.unwrap_or_else(|| {
                                        bridge_error(
                                            BridgeErrorCode::SimulationFailed,
                                            BridgeStage::Submit,
                                            false,
                                            "the submitted transaction failed on-chain",
                                        )
                                    }),
                                    current_now,
                                )?;
                            }
                            StepOutcomeKind::Unknown => {
                                if let (Some(rev), Some(pd)) =
                                    (preview_revision, preview_digest_from_record(&task))
                                {
                                    let closed = record_preview_outcome(
                                        deps,
                                        pd,
                                        rev,
                                        BridgePreviewOutcome::Unknown,
                                        current_now,
                                    )?;
                                    preview_revision = Some(closed.revision());
                                }
                                next = task.status_unknown(tx, current_now)?;
                            }
                            StepOutcomeKind::Pending => {
                                next = task.status_pending(tx, current_now)?;
                            }
                        }
                    }
                    BridgeTaskRequirement::SimulateStep { .. }
                    | BridgeTaskRequirement::StorePreview { .. } => {
                        next = task.simulation_failed(
                            bridge_error(
                                BridgeErrorCode::SimulationFailed,
                                BridgeStage::Simulate,
                                false,
                                "re-simulate through the simulate-only command first",
                            ),
                            current_now,
                        )?;
                    }
                }
            }
        }
    }
}

fn preview_digest_from_record(task: &BridgeTransferTask) -> Option<BridgeDigest> {
    let field = match task.step_kind() {
        BridgeWriteStep::Approve => task.record().approve().step_digest(),
        BridgeWriteStep::Burn => task.record().burn().step_digest(),
        BridgeWriteStep::Receive => task.record().receive().step_digest(),
    };
    field
}

fn find_digest(_tx: &BridgeTransactionIdentity, task: &BridgeTransferTask) -> Option<BridgeDigest> {
    preview_digest_from_record(task)
}

fn run_approve(
    parsed: &ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
    now: Timestamp,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    token: EvmAddress,
    spender: EvmAddress,
    allowance: UsdcAmount,
) -> Result<BridgeReport, BridgeError> {
    let source = route.source();
    if source == BridgeChain::SolanaMainnetBeta {
        return Err(unsupported_stage(BridgeStage::Approve));
    }
    let profile =
        EvmProfile::select(source).map_err(|error| evm_error(error, BridgeStage::Approve))?;
    ValidateAssetTask::new()
        .run(ValidateAssetInput::Address {
            profile,
            address: token.clone(),
        })
        .into_result()
        .map_err(|error| evm_error(error, BridgeStage::Approve))?;
    ValidateSpenderTask::new()
        .run(ValidateSpenderInput {
            profile,
            spender: spender.clone(),
        })
        .into_result()
        .map_err(|error| evm_error(error, BridgeStage::Approve))?;
    let recipient = placeholder_approve_recipient(deps, route)?;
    let transfer_id = RuntimeNow::approve_transfer_id(route, &payer, &token, &spender, allowance);
    let request_id = RuntimeNow::bridge_source_request_id("approve", transfer_id.as_str());
    let initial = new_record(
        transfer_id.clone(),
        route,
        request_id,
        payer.clone(),
        recipient,
        allowance,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeStepState::NotStarted,
        now,
    )?;
    let mode = match parsed.execution() {
        BridgeExecutionMode::Simulate => {
            // Observe allowance first: sufficient allowance skips approval.
            let verify_task = verify_network_task(deps, source)?;
            let _ = evm_outcome(retry_evm(deps, || verify_task.run()))?;
            let owner = match payer.address() {
                ChainAddress::Evm(address) => address.clone(),
                ChainAddress::Solana(_) => return Err(unsupported_stage(BridgeStage::Approve)),
            };
            let (mut revision, existing) = ensure_record(deps, initial, now)?;
            let allowance_task = read_allowance_task(deps, source)?;
            let decision = retry_evm(deps, || allowance_task.run(&owner, &spender));
            if let Ok(observation) = decision.into_result() {
                match DecideApprovalTask::new().run(DecideApprovalInput {
                    source,
                    owner: owner.clone(),
                    spender: spender.clone(),
                    required: allowance,
                    current: observation.allowance(),
                }) {
                    DecideApprovalOutcome::Skip { .. } => {
                        let mut parts = parts_from_record(
                            BridgeCommand::Approve,
                            &existing,
                            BridgeStepResult::Completed,
                            SubmittedState::False,
                            now,
                        );
                        parts.transfer_status = BridgeTransferStatus::ApproveSkipped;
                        parts.next_step = Some(BridgeNextStep::Burn);
                        parts.warnings = vec![
                            "approval skipped: existing allowance covers the requested amount"
                                .to_string(),
                        ];
                        parts.missing.push((
                            "confirmationDigest",
                            "approval skipped; no preview digest is issued",
                        ));
                        parts
                            .missing
                            .push(("expiresAt", "approval skipped; no preview expiry is issued"));
                        return seal_report(parts);
                    }
                    DecideApprovalOutcome::ExactAmount { .. } => {}
                    DecideApprovalOutcome::UnsupportedSource => {
                        return Err(evm_error(
                            uniclaviger_evm::EvmError::UnsupportedNetwork,
                            BridgeStage::Approve,
                        ));
                    }
                    DecideApprovalOutcome::WrongSpender => {
                        return Err(evm_error(
                            uniclaviger_evm::EvmError::SpenderNotAllowed,
                            BridgeStage::Approve,
                        ));
                    }
                }
            }
            let mut task = BridgeTransferTask::new(
                existing.clone(),
                BridgeWriteStep::Approve,
                payer.clone(),
                BridgeRequestMode::Simulate,
                BridgeExecutionAuthority::Disabled,
            )
            .map_err(|error| {
                bridge_error(
                    error.code(),
                    error.stage(),
                    error.retryable(),
                    "start the approve simulation with explicit authorization",
                )
            })?;
            let report = simulate_task(
                deps,
                &mut task,
                &existing,
                &mut revision,
                BridgeWriteStep::Approve,
                &payer,
                None,
                now,
            )?;
            return Ok(report);
        }
        BridgeExecutionMode::Execute(digest) => digest,
    };
    let (mut revision, existing) = ensure_record(deps, initial, now)?;
    execute_step(
        deps,
        &existing,
        &mut revision,
        BridgeWriteStep::Approve,
        &payer,
        mode,
        now,
    )
}

fn run_burn(
    parsed: &ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
    now: Timestamp,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    recipient: ChainAccountAddress,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
) -> Result<BridgeReport, BridgeError> {
    let bridge_recipient = recipient_from_input(deps, route, &recipient)?;
    let approve_state = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let profile = EvmProfile::select(route.source())
                .map_err(|error| evm_error(error, BridgeStage::Burn))?;
            let verify_task = verify_network_task(deps, route.source())?;
            let _ = evm_outcome(retry_evm(deps, || verify_task.run()))?;
            let owner = match payer.address() {
                ChainAddress::Evm(address) => address.clone(),
                ChainAddress::Solana(_) => return Err(unsupported_stage(BridgeStage::Burn)),
            };
            let spender = profile.token_messenger_v2();
            let allowance_task = read_allowance_task(deps, route.source())?;
            let observation = retry_evm(deps, || allowance_task.run(&owner, &spender))
                .into_result()
                .map_err(|error| evm_error(error, BridgeStage::Burn))?;
            match DecideApprovalTask::new().run(DecideApprovalInput {
                source: route.source(),
                owner,
                spender,
                required: amount,
                current: observation.allowance(),
            }) {
                DecideApprovalOutcome::Skip { .. } => BridgeStepState::Skipped,
                DecideApprovalOutcome::ExactAmount { .. } => {
                    return Err(bridge_error(
                        BridgeErrorCode::ApprovalRequired,
                        BridgeStage::Burn,
                        false,
                        "execute the approve step for the exact spender and amount before burning",
                    ));
                }
                DecideApprovalOutcome::UnsupportedSource => {
                    return Err(evm_error(
                        uniclaviger_evm::EvmError::UnsupportedNetwork,
                        BridgeStage::Burn,
                    ));
                }
                DecideApprovalOutcome::WrongSpender => {
                    return Err(evm_error(
                        uniclaviger_evm::EvmError::SpenderNotAllowed,
                        BridgeStage::Burn,
                    ));
                }
            }
        }
        BridgeChain::SolanaMainnetBeta => BridgeStepState::Skipped,
    };
    let transfer_id =
        RuntimeNow::bridge_transfer_id(route, &payer, &bridge_recipient, amount, mode, fee_bound);
    let request_id = RuntimeNow::bridge_source_request_id("burn", transfer_id.as_str());
    let initial = new_record(
        transfer_id.clone(),
        route,
        request_id,
        payer.clone(),
        bridge_recipient,
        amount,
        mode,
        fee_bound,
        approve_state,
        now,
    )?;
    let message_id = RuntimeNow::simulated_burn_message_id(&transfer_id, amount, mode, fee_bound);
    match parsed.execution() {
        BridgeExecutionMode::Simulate => {
            let (mut revision, existing) = ensure_record(deps, initial, now)?;
            let mut task = BridgeTransferTask::new(
                existing.clone(),
                BridgeWriteStep::Burn,
                payer.clone(),
                BridgeRequestMode::Simulate,
                BridgeExecutionAuthority::Disabled,
            )
            .map_err(|error| {
                bridge_error(
                    error.code(),
                    error.stage(),
                    error.retryable(),
                    "burn simulation prerequisites are not complete",
                )
            })?;
            let report = simulate_task(
                deps,
                &mut task,
                &existing,
                &mut revision,
                BridgeWriteStep::Burn,
                &payer,
                Some(message_id),
                now,
            )?;
            Ok(report)
        }
        BridgeExecutionMode::Execute(digest) => {
            let (mut revision, existing) = ensure_record(deps, initial, now)?;
            execute_step(
                deps,
                &existing,
                &mut revision,
                BridgeWriteStep::Burn,
                &payer,
                digest,
                now,
            )
        }
    }
}

fn run_receive(
    parsed: &ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
    now: Timestamp,
    transfer_id: BridgeTransferId,
    destination: BridgeChain,
    payer: ChainAccountAddress,
    message_id: Option<MessageId>,
) -> Result<BridgeReport, BridgeError> {
    let (mut revision, record) = load_record_by_id(deps, &transfer_id, now).map_err(|_| {
        bridge_error(
            BridgeErrorCode::StoreUnavailable,
            BridgeStage::Receive,
            false,
            "load the durable transfer record before receive",
        )
    })?;
    if record.route().destination() != destination {
        return Err(bridge_error(
            BridgeErrorCode::WrongChain,
            BridgeStage::Receive,
            false,
            "receive destination must match the transfer route destination",
        ));
    }
    if payer.chain() != destination {
        return Err(bridge_error(
            BridgeErrorCode::WrongChain,
            BridgeStage::Receive,
            false,
            "receive payer must be on the destination chain",
        ));
    }
    let recorded_message = record.message_id().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Receive,
            false,
            "receive requires a confirmed source burn message identity",
        )
    })?;
    let effective_message = effective_message_id(&record).unwrap_or(recorded_message);
    if let Some(selected) = message_id {
        if selected != recorded_message && selected != effective_message {
            return Err(bridge_error(
                BridgeErrorCode::MessageMismatch,
                BridgeStage::Receive,
                false,
                "message-id must match the effective recorded transfer message",
            ));
        }
    }
    match parsed.execution() {
        BridgeExecutionMode::Simulate => {
            let mut task = BridgeTransferTask::new(
                record.clone(),
                BridgeWriteStep::Receive,
                payer.clone(),
                BridgeRequestMode::Simulate,
                BridgeExecutionAuthority::Disabled,
            )
            .map_err(|error| {
                bridge_error(
                    error.code(),
                    error.stage(),
                    error.retryable(),
                    "receive prerequisites are not complete",
                )
            })?;
            let report = simulate_task(
                deps,
                &mut task,
                &record,
                &mut revision,
                BridgeWriteStep::Receive,
                &payer,
                Some(effective_message),
                now,
            )?;
            Ok(report)
        }
        BridgeExecutionMode::Execute(digest) => execute_step(
            deps,
            &record,
            &mut revision,
            BridgeWriteStep::Receive,
            &payer,
            digest,
            now,
        ),
    }
}

pub(crate) fn run_write(
    parsed: &ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    match parsed.input() {
        BridgeCommandInput::Approve {
            route,
            payer,
            token,
            spender,
            allowance,
        } => run_approve(
            parsed,
            deps,
            now,
            *route,
            payer.clone(),
            token.clone(),
            spender.clone(),
            *allowance,
        ),
        BridgeCommandInput::Burn {
            route,
            payer,
            recipient,
            amount,
            mode,
            fee_bound,
        } => run_burn(
            parsed,
            deps,
            now,
            *route,
            payer.clone(),
            recipient.clone(),
            *amount,
            *mode,
            *fee_bound,
        ),
        BridgeCommandInput::Receive {
            transfer_id,
            destination,
            payer,
            message_id,
        } => run_receive(
            parsed,
            deps,
            now,
            transfer_id.clone(),
            *destination,
            payer.clone(),
            *message_id,
        ),
        _ => Err(unsupported_stage(BridgeStage::Resolve)),
    }
}
