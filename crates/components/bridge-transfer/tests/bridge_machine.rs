//! I01 bridge-transfer component tests: full machine grids, bounded reachable
//! paths, simulation/execution separation, digest field sensitivity, TTL and
//! clock boundaries, fee bound equality, cross-step digest reuse rejection,
//! R8 fail-closed execution, status/resume restoration and candidate selection.

use std::fs;
use std::path::Path;

use uniclaviger_component_bridge_transfer::task::ClaimStepPreviewAnswer;
use uniclaviger_component_bridge_transfer::{
    ApproveInput, ApproveOutcome, ApproveTask, BridgeAttestationSession, BridgeExecutionAuthority,
    BridgeRequestMode, BridgeResumeAction, BridgeStepBinding, BridgeStepPreview,
    BridgeTaskRequirement, BridgeTaskStep, BridgeTransferTask, CheckProtocolAmountInput,
    CheckProtocolAmountTask, EvidenceExpectation, InspectTransferInput, InspectTransferTask,
    ListRoutesInput, ListRoutesOutcome, ListRoutesTask, ObservedMessageEvidence,
    ObservedProofEvidence, PrepareRecipientFact, PrepareTransferAllowanceFact,
    PrepareTransferApproval, PrepareTransferQuoteFact, PrepareTransferRecipientInput,
    PrepareTransferStep, PrepareTransferTask, ProofEvidenceState, QuoteTransferCosts,
    QuoteTransferFailure, QuoteTransferInput, QuoteTransferOutcome, QuoteTransferStep,
    QuoteTransferTask, RefreshProofInput, RefreshProofTask, ResolveEvidenceInput,
    ResolveEvidenceOutcome, ResolveEvidenceTask, ResolvedEvidence, ResumeTransferInput,
    ResumeTransferTask, SelectMessageInput, SelectMessageOutcome, SelectMessageTask,
    StepDigestInput, StepDigestTask, approve_flow, bridge_attestation_flow,
    bridge_step_execution_flow, bridge_step_simulation_flow, burn_flow, check_protocol_amount_flow,
    inspect_transfer_flow, list_routes_flow, prepare_transfer_flow, quote_transfer_flow,
    receive_flow, refresh_proof_flow, resolve_evidence_flow, resume_transfer_flow,
    select_message_flow, step_digest_flow,
};
use uniclaviger_component_bridge_transfer::{
    BurnAllowanceDecision, BurnGateTask, BurnInput, BurnTask, ReceiveGateTask, ReceiveInput,
    ReceiveOutcome, ReceiveTask,
};
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, RequestId, Revision, Slot, Timestamp, WalletAddress};
use uniclaviger_data::signer::{SignatureScheme, SignerKeySlot};
use uniclaviger_data::write::{MessageDigest, SignatureBytes};
use uniclaviger_kernel::{MachineSpec, validate_machine};

const TIME: i64 = 1_700_000_000_000;

fn sol(byte: u8) -> WalletAddress {
    WalletAddress::from_bytes([byte; 32])
}

fn mint() -> MintId {
    MintId(sol(9).to_string())
}

fn evm(byte: u8) -> EvmAddress {
    EvmAddress::from_bytes([byte; 20]).unwrap()
}

fn eth_to_sol() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta)
}

fn sol_to_eth() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet)
}

fn payer(route: BridgeRoute) -> ChainAccountAddress {
    if route.source().evm_chain_id().is_some() {
        ChainAccountAddress::evm(route.source(), evm(0x11)).unwrap()
    } else {
        ChainAccountAddress::solana(sol(0x12))
    }
}

fn recipient(route: BridgeRoute) -> BridgeRecipient {
    if route.destination() == BridgeChain::SolanaMainnetBeta {
        let owner = sol(0x55);
        let ata = sol(0x66);
        BridgeRecipient::solana(
            SolanaUsdcRecipient::new(owner.clone(), mint(), ata, mint(), owner).unwrap(),
        )
        .unwrap()
    } else {
        BridgeRecipient::evm(route.destination(), evm(0x77)).unwrap()
    }
}

fn asset(route: BridgeRoute) -> NativeUsdcAsset {
    if route.source().evm_chain_id().is_some() {
        NativeUsdcAsset::evm(route.source(), evm(0x22)).unwrap()
    } else {
        NativeUsdcAsset::solana(mint()).unwrap()
    }
}

fn message_id(byte: u8) -> MessageId {
    MessageId::from_bytes([byte; 32]).unwrap()
}

fn tx_for(chain: BridgeChain, hash_byte: u8) -> BridgeTransactionIdentity {
    if chain.evm_chain_id().is_some() {
        let hash = EvmTransactionHash::from_bytes([hash_byte; 32]).unwrap();
        BridgeTransactionIdentity::evm(chain, hash).unwrap()
    } else {
        BridgeTransactionIdentity::solana(SignatureBytes::from_bytes([hash_byte; 64]))
    }
}

fn verified(route: BridgeRoute, amount: UsdcAmount) -> VerifiedTransferFacts {
    VerifiedTransferFacts::new(
        route.source_domain(),
        route.destination_domain(),
        asset(route),
        amount,
        recipient(route),
    )
    .unwrap()
}

fn step_record(
    step: BridgeWriteStep,
    state: BridgeStepState,
    tx: Option<BridgeTransactionIdentity>,
    digest: Option<BridgeDigest>,
) -> BridgeStepRecord {
    BridgeStepRecord::new(step, state, tx, digest).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn make_record(
    route: BridgeRoute,
    transfer_id: &str,
    source_request_id: &str,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    burn_tx: Option<BridgeTransactionIdentity>,
    message_id: Option<MessageId>,
    verified: Option<VerifiedTransferFacts>,
    approve: BridgeStepRecord,
    burn: BridgeStepRecord,
    receive: BridgeStepRecord,
) -> BridgeTransferRecord {
    BridgeTransferRecord::new(
        BridgeTransferId::parse(transfer_id).unwrap(),
        route,
        RequestId(source_request_id.to_string()),
        payer,
        recipient,
        amount,
        mode,
        fee_bound,
        status,
        next_step,
        burn_tx,
        message_id,
        verified,
        approve,
        burn,
        receive,
        Vec::new(),
        Timestamp::from_millis(TIME),
    )
    .unwrap()
}

fn amount() -> UsdcAmount {
    UsdcAmount::new(100_000_000).unwrap()
}

fn fee_bound() -> UsdcFee {
    UsdcFee::new(1_000_000).unwrap()
}

fn approve_not_started() -> BridgeStepRecord {
    step_record(
        BridgeWriteStep::Approve,
        BridgeStepState::NotStarted,
        None,
        None,
    )
}

fn approve_skipped() -> BridgeStepRecord {
    step_record(
        BridgeWriteStep::Approve,
        BridgeStepState::Skipped,
        None,
        None,
    )
}

fn not_started(step: BridgeWriteStep) -> BridgeStepRecord {
    step_record(step, BridgeStepState::NotStarted, None, None)
}

fn approve_ready_record() -> BridgeTransferRecord {
    let route = eth_to_sol();
    make_record(
        route,
        "transfer-approve-001",
        "request-approve-001",
        payer(route),
        recipient(route),
        amount(),
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::Precheck,
        BridgeNextStep::Precheck,
        None,
        None,
        None,
        approve_not_started(),
        not_started(BridgeWriteStep::Burn),
        not_started(BridgeWriteStep::Receive),
    )
}

fn burn_ready_record(route: BridgeRoute) -> BridgeTransferRecord {
    make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        amount(),
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::ApproveSkipped,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        approve_skipped(),
        not_started(BridgeWriteStep::Burn),
        not_started(BridgeWriteStep::Receive),
    )
}

fn burn_simulated_record(route: BridgeRoute, digest: BridgeDigest) -> BridgeTransferRecord {
    make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        amount(),
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::BurnSimulated,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            None,
            Some(digest),
        ),
        not_started(BridgeWriteStep::Receive),
    )
}

fn burn_confirmed_record(route: BridgeRoute) -> BridgeTransferRecord {
    let burn_tx = tx_for(route.source(), 0x21);
    let amount = amount();
    make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::AttestationReady,
        BridgeNextStep::Receive,
        Some(burn_tx.clone()),
        Some(message_id(3)),
        Some(verified(route, amount)),
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(burn_tx),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        not_started(BridgeWriteStep::Receive),
    )
}

fn receive_simulated_record(route: BridgeRoute, digest: BridgeDigest) -> BridgeTransferRecord {
    let burn_tx = tx_for(route.source(), 0x21);
    let amount = amount();
    make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::ReceiveSimulated,
        BridgeNextStep::Receive,
        Some(burn_tx.clone()),
        Some(message_id(3)),
        Some(verified(route, amount)),
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(burn_tx),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Simulated,
            None,
            Some(digest),
        ),
    )
}

fn step_account(route: BridgeRoute, step: BridgeWriteStep) -> ChainAccountAddress {
    match step {
        BridgeWriteStep::Approve | BridgeWriteStep::Burn => payer(route),
        BridgeWriteStep::Receive => {
            if route.destination().evm_chain_id().is_some() {
                ChainAccountAddress::evm(route.destination(), evm(0x44)).unwrap()
            } else {
                ChainAccountAddress::solana(sol(0x45))
            }
        }
    }
}

fn preview_for(
    record: BridgeTransferRecord,
    step: BridgeWriteStep,
    message: Option<MessageId>,
    nonce: &str,
    issued_at: i64,
) -> (BridgeTransferTask, BridgeStepPreview) {
    let route = record.route();
    let task = BridgeTransferTask::new(
        record,
        step,
        step_account(route, step),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    let preview = task
        .build_preview(message, nonce, Timestamp::from_millis(issued_at))
        .unwrap();
    (task, preview)
}

fn receipt_for(
    preview: &BridgeStepPreview,
    message: Option<MessageId>,
    slot: u64,
) -> BridgeSimulationReceipt {
    let step = preview.binding().step();
    let diff = BridgeStateDiff::new(
        preview.binding().step_chain(),
        preview.binding().account().clone(),
        vec![1],
        vec![2],
    )
    .unwrap();
    BridgeSimulationReceipt::new(
        step,
        preview.digest(),
        if step == BridgeWriteStep::Approve {
            None
        } else {
            Some(MessageDigest::from_bytes([5; 32]))
        },
        message,
        Slot(slot),
        SimulationResult::succeeded(),
        vec![diff],
    )
    .unwrap()
}

fn execute_task(
    record: BridgeTransferRecord,
    step: BridgeWriteStep,
    digest: BridgeDigest,
) -> BridgeTransferTask {
    BridgeTransferTask::new(
        record.clone(),
        step,
        step_account(record.route(), step),
        BridgeRequestMode::Execute(digest),
        BridgeExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap()
}

fn execute_setup(
    route: BridgeRoute,
) -> (
    BridgeTransferTask,
    BridgePreviewRecord,
    BridgeSimulationReceipt,
) {
    let base = burn_ready_record(route);
    let (_, preview) = preview_for(
        base,
        BridgeWriteStep::Burn,
        Some(message_id(3)),
        "nonce-burn",
        TIME,
    );
    let record = burn_simulated_record(route, preview.digest());
    let stored =
        record_step_preview(&preview, Revision::INITIAL, BridgePreviewState::Available).unwrap();
    let task = execute_task(record, BridgeWriteStep::Burn, preview.digest());
    let receipt = receipt_for(&preview, Some(message_id(3)), 42);
    (task, stored, receipt)
}

fn claim_answer(available: &BridgePreviewRecord, claimed_at: i64) -> ClaimStepPreviewAnswer {
    let claimed = BridgePreviewRecord::new(
        available.digest(),
        available.transfer_id().clone(),
        available.source_request_id().clone(),
        available.step(),
        available.route(),
        available.amount(),
        available.mode(),
        available.fee_bound(),
        available.recipient().clone(),
        available.message_id(),
        available.canonical_payload().to_vec(),
        available.nonce().to_string(),
        available.issued_at(),
        available.expires_at(),
        available.revision().next(),
        BridgePreviewState::Claimed {
            claimed_at: Timestamp::from_millis(claimed_at),
        },
    )
    .unwrap();
    ClaimStepPreviewAnswer::Claimed(claimed)
}

fn assert_machine_shape(spec: &MachineSpec) {
    assert_eq!(validate_machine(spec), Ok(()), "{} invalid", spec.name);
    assert!(
        spec.open.is_empty(),
        "{} must declare every cell",
        spec.name
    );
    for state in spec.states {
        if spec.terminal.contains(state) {
            continue;
        }
        for event in spec.events {
            assert!(
                spec.transitions
                    .iter()
                    .any(|transition| transition.from == *state && transition.event == *event),
                "{} missing cell ({state}, {event})",
                spec.name
            );
        }
    }
    for transition in spec.transitions {
        assert!(
            !spec.terminal.contains(&transition.from),
            "{} terminal {} has outgoing edge",
            spec.name,
            transition.from
        );
    }
}

fn bounded_walk<S, E, F>(events: &[E], initial: S, depth: usize, step: &F) -> usize
where
    S: Copy,
    E: Copy,
    F: Fn(S, E) -> Option<S>,
{
    if depth == 0 {
        return 1;
    }
    let mut count = 0;
    for event in events {
        let next = step(initial, *event).unwrap_or(initial);
        count += bounded_walk(events, next, depth - 1, step);
    }
    count
}

fn reachable_count<S, E>(
    initial: S,
    states: &[S],
    events: &[E],
    step: impl Fn(S, E) -> Option<S>,
) -> usize
where
    S: Copy + PartialEq,
    E: Copy,
{
    let mut reached = vec![initial];
    loop {
        let before = reached.len();
        for state in reached.clone() {
            for event in events {
                if let Some(next) = step(state, *event) {
                    if !reached.contains(&next) {
                        reached.push(next);
                    }
                }
            }
        }
        if reached.len() == before {
            break;
        }
    }
    for state in states {
        assert!(reached.contains(state));
    }
    reached.len()
}

#[allow(clippy::too_many_arguments)]
fn bind_step_binding(
    transfer_id: BridgeTransferId,
    source_request_id: RequestId,
    step: BridgeWriteStep,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    account: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    message_id: Option<MessageId>,
    signer_slot: SignerKeySlot,
    signer_scheme: SignatureScheme,
) -> Result<BridgeStepBinding, BridgeError> {
    StepDigestTask::new()
        .run(StepDigestInput::BindFields {
            transfer_id,
            source_request_id,
            step,
            route,
            payer,
            account,
            recipient,
            amount,
            mode,
            fee_bound,
            message_id,
            signer_slot,
            signer_scheme,
        })
        .into_binding()
}

fn build_step_preview(
    binding: BridgeStepBinding,
    nonce: &str,
    issued_at: Timestamp,
    expires_at: Timestamp,
) -> Result<BridgeStepPreview, BridgeError> {
    StepDigestTask::new()
        .run(StepDigestInput::BuildPreview {
            binding,
            nonce: nonce.to_string(),
            issued_at,
            expires_at: Some(expires_at),
        })
        .into_preview()
}

fn record_step_preview(
    preview: &BridgeStepPreview,
    revision: Revision,
    state: BridgePreviewState,
) -> Result<BridgePreviewRecord, BridgeError> {
    StepDigestTask::new()
        .run(StepDigestInput::RecordPreview {
            preview,
            revision,
            state,
        })
        .into_record()
}

#[test]
fn every_machine_has_full_cells_and_bounded_reachable_paths() {
    for spec in [
        &list_routes_flow::SPEC,
        &check_protocol_amount_flow::SPEC,
        &quote_transfer_flow::SPEC,
        &prepare_transfer_flow::SPEC,
        &refresh_proof_flow::SPEC,
        &inspect_transfer_flow::SPEC,
        &resolve_evidence_flow::SPEC,
        &resume_transfer_flow::SPEC,
        &select_message_flow::SPEC,
        &step_digest_flow::SPEC,
        &approve_flow::SPEC,
        &burn_flow::SPEC,
        &receive_flow::SPEC,
        &bridge_step_simulation_flow::SPEC,
        &bridge_step_execution_flow::SPEC,
        &bridge_attestation_flow::SPEC,
    ] {
        assert_machine_shape(spec);
    }

    assert_eq!(
        bounded_walk(
            list_routes_flow::Event::ALL,
            list_routes_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        list_routes_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        list_routes_flow::State::Routes,
        list_routes_flow::State::UnsupportedRoute,
    ] {
        for event in list_routes_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            list_routes_flow::State::Requested,
            list_routes_flow::State::ALL,
            list_routes_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        list_routes_flow::State::ALL.len()
    );
    assert_eq!(
        list_routes_flow::State::Requested.step(list_routes_flow::Event::Routes),
        None
    );
    assert_eq!(
        list_routes_flow::State::Classifying.step(list_routes_flow::Event::Start),
        None
    );

    assert_eq!(
        bounded_walk(
            check_protocol_amount_flow::Event::ALL,
            check_protocol_amount_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        check_protocol_amount_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        check_protocol_amount_flow::State::Checked,
        check_protocol_amount_flow::State::Refused,
    ] {
        for event in check_protocol_amount_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            check_protocol_amount_flow::State::Requested,
            check_protocol_amount_flow::State::ALL,
            check_protocol_amount_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        check_protocol_amount_flow::State::ALL.len()
    );
    assert_eq!(
        check_protocol_amount_flow::State::Requested
            .step(check_protocol_amount_flow::Event::Checked),
        None
    );
    assert_eq!(
        check_protocol_amount_flow::State::Checking.step(check_protocol_amount_flow::Event::Start),
        None
    );

    assert_eq!(
        bounded_walk(
            quote_transfer_flow::Event::ALL,
            quote_transfer_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        quote_transfer_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        quote_transfer_flow::State::Quote,
        quote_transfer_flow::State::WithUnknownCosts,
        quote_transfer_flow::State::InvalidAmount,
        quote_transfer_flow::State::FeeExceeded,
        quote_transfer_flow::State::CapacityInsufficient,
    ] {
        for event in quote_transfer_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            quote_transfer_flow::State::Requested,
            quote_transfer_flow::State::ALL,
            quote_transfer_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        quote_transfer_flow::State::ALL.len()
    );
    assert_eq!(
        quote_transfer_flow::State::Requested.step(quote_transfer_flow::Event::TermsAccepted),
        None
    );
    assert_eq!(
        quote_transfer_flow::State::ResolvingTerms.step(quote_transfer_flow::Event::CostsResolved),
        None
    );

    assert_eq!(
        bounded_walk(
            prepare_transfer_flow::Event::ALL,
            prepare_transfer_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        prepare_transfer_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        prepare_transfer_flow::State::Ready,
        prepare_transfer_flow::State::ApprovalNeeded,
        prepare_transfer_flow::State::Gaps,
        prepare_transfer_flow::State::MissingRecipient,
        prepare_transfer_flow::State::InvalidQuote,
    ] {
        for event in prepare_transfer_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            prepare_transfer_flow::State::Requested,
            prepare_transfer_flow::State::ALL,
            prepare_transfer_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        prepare_transfer_flow::State::ALL.len()
    );
    assert_eq!(
        prepare_transfer_flow::State::Requested
            .step(prepare_transfer_flow::Event::RecipientAccepted),
        None
    );
    assert_eq!(
        prepare_transfer_flow::State::ResolvingRecipient
            .step(prepare_transfer_flow::Event::QuoteAccepted),
        None
    );
    assert_eq!(
        prepare_transfer_flow::State::ResolvingQuote.step(prepare_transfer_flow::Event::Finalize),
        None
    );
    assert_eq!(
        prepare_transfer_flow::State::ResolvingAllowance
            .step(prepare_transfer_flow::Event::QuoteAccepted),
        None
    );

    assert_eq!(
        bounded_walk(
            select_message_flow::Event::ALL,
            select_message_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        select_message_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        select_message_flow::State::Selected,
        select_message_flow::State::NoCandidate,
        select_message_flow::State::SelectionRequired,
        select_message_flow::State::WrongMessage,
    ] {
        for event in select_message_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            select_message_flow::State::Requested,
            select_message_flow::State::ALL,
            select_message_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        select_message_flow::State::ALL.len()
    );
    assert_eq!(
        select_message_flow::State::Requested.step(select_message_flow::Event::Selected),
        None
    );
    assert_eq!(
        select_message_flow::State::Selecting.step(select_message_flow::Event::Start),
        None
    );

    assert_eq!(
        bounded_walk(
            resume_transfer_flow::Event::ALL,
            resume_transfer_flow::State::Inspect,
            3,
            &|state, event| state.step(event),
        ),
        resume_transfer_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        resume_transfer_flow::State::Restored,
        resume_transfer_flow::State::AwaitProof,
        resume_transfer_flow::State::ReceivePossible,
        resume_transfer_flow::State::Complete,
        resume_transfer_flow::State::ManualIntervention,
    ] {
        for event in resume_transfer_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            resume_transfer_flow::State::Inspect,
            resume_transfer_flow::State::ALL,
            resume_transfer_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        resume_transfer_flow::State::ALL.len()
    );

    assert_eq!(
        bounded_walk(
            refresh_proof_flow::Event::ALL,
            refresh_proof_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        refresh_proof_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        refresh_proof_flow::State::Ready,
        refresh_proof_flow::State::Pending,
        refresh_proof_flow::State::Expired,
        refresh_proof_flow::State::RateLimited,
        refresh_proof_flow::State::InvalidProof,
    ] {
        for event in refresh_proof_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            refresh_proof_flow::State::Requested,
            refresh_proof_flow::State::ALL,
            refresh_proof_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        refresh_proof_flow::State::ALL.len()
    );
    assert_eq!(
        refresh_proof_flow::State::Requested.step(refresh_proof_flow::Event::Ready),
        None
    );
    assert_eq!(
        refresh_proof_flow::State::Refreshing.step(refresh_proof_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            inspect_transfer_flow::Event::ALL,
            inspect_transfer_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        inspect_transfer_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        inspect_transfer_flow::State::Progress,
        inspect_transfer_flow::State::Partial,
        inspect_transfer_flow::State::ManualIntervention,
        inspect_transfer_flow::State::NotFound,
        inspect_transfer_flow::State::AmbiguousSource,
    ] {
        for event in inspect_transfer_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            inspect_transfer_flow::State::Requested,
            inspect_transfer_flow::State::ALL,
            inspect_transfer_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        inspect_transfer_flow::State::ALL.len()
    );
    assert_eq!(
        inspect_transfer_flow::State::Requested.step(inspect_transfer_flow::Event::Progress),
        None
    );
    assert_eq!(
        inspect_transfer_flow::State::Inspecting.step(inspect_transfer_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            resolve_evidence_flow::Event::ALL,
            resolve_evidence_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        resolve_evidence_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        resolve_evidence_flow::State::Matched,
        resolve_evidence_flow::State::PendingVerification,
        resolve_evidence_flow::State::Conflicting,
        resolve_evidence_flow::State::IdentityMismatch,
        resolve_evidence_flow::State::InvalidAttestation,
    ] {
        for event in resolve_evidence_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            resolve_evidence_flow::State::Requested,
            resolve_evidence_flow::State::ALL,
            resolve_evidence_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        resolve_evidence_flow::State::ALL.len()
    );
    assert_eq!(
        resolve_evidence_flow::State::Requested.step(resolve_evidence_flow::Event::ResolvedMatched),
        None
    );
    assert_eq!(
        resolve_evidence_flow::State::Resolving.step(resolve_evidence_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            step_digest_flow::Event::ALL,
            step_digest_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        step_digest_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        step_digest_flow::State::Bound,
        step_digest_flow::State::Preview,
        step_digest_flow::State::Verified,
        step_digest_flow::State::Recorded,
        step_digest_flow::State::ClockRegressed,
        step_digest_flow::State::Expired,
        step_digest_flow::State::Refused,
    ] {
        for event in step_digest_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            step_digest_flow::State::Requested,
            step_digest_flow::State::ALL,
            step_digest_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        step_digest_flow::State::ALL.len()
    );
    assert_eq!(
        step_digest_flow::State::Requested.step(step_digest_flow::Event::Bound),
        None
    );
    assert_eq!(
        step_digest_flow::State::Classifying.step(step_digest_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            approve_flow::Event::ALL,
            approve_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        approve_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        approve_flow::State::Intent,
        approve_flow::State::Skipped,
        approve_flow::State::Preview,
        approve_flow::State::Execute,
        approve_flow::State::Reissue,
        approve_flow::State::Report,
        approve_flow::State::Refused,
    ] {
        for event in approve_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            approve_flow::State::Requested,
            approve_flow::State::ALL,
            approve_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        approve_flow::State::ALL.len()
    );
    assert_eq!(
        approve_flow::State::Requested.step(approve_flow::Event::Intent),
        None
    );
    assert_eq!(
        approve_flow::State::Classifying.step(approve_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            burn_flow::Event::ALL,
            burn_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        burn_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        burn_flow::State::Intent,
        burn_flow::State::Preview,
        burn_flow::State::Execute,
        burn_flow::State::Reissue,
        burn_flow::State::Report,
        burn_flow::State::Refused,
    ] {
        for event in burn_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            burn_flow::State::Requested,
            burn_flow::State::ALL,
            burn_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        burn_flow::State::ALL.len()
    );
    assert_eq!(
        burn_flow::State::Requested.step(burn_flow::Event::Intent),
        None
    );
    assert_eq!(
        burn_flow::State::Classifying.step(burn_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            receive_flow::Event::ALL,
            receive_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        receive_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        receive_flow::State::Intent,
        receive_flow::State::Preview,
        receive_flow::State::Execute,
        receive_flow::State::Reissue,
        receive_flow::State::Report,
        receive_flow::State::Refused,
    ] {
        for event in receive_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            receive_flow::State::Requested,
            receive_flow::State::ALL,
            receive_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        receive_flow::State::ALL.len()
    );
    assert_eq!(
        receive_flow::State::Requested.step(receive_flow::Event::Intent),
        None
    );
    assert_eq!(
        receive_flow::State::Classifying.step(receive_flow::Event::Begin),
        None
    );

    assert_eq!(
        bounded_walk(
            bridge_step_simulation_flow::Event::ALL,
            bridge_step_simulation_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        bridge_step_simulation_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        bridge_step_simulation_flow::State::Simulated,
        bridge_step_simulation_flow::State::SimulationFailed,
        bridge_step_simulation_flow::State::Refused,
    ] {
        for event in bridge_step_simulation_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            bridge_step_simulation_flow::State::Requested,
            bridge_step_simulation_flow::State::ALL,
            bridge_step_simulation_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        bridge_step_simulation_flow::State::ALL.len()
    );

    assert_eq!(
        bounded_walk(
            bridge_step_execution_flow::Event::ALL,
            bridge_step_execution_flow::State::Execute,
            3,
            &|state, event| state.step(event),
        ),
        bridge_step_execution_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        bridge_step_execution_flow::State::Confirmed,
        bridge_step_execution_flow::State::Failed,
        bridge_step_execution_flow::State::Rejected,
        bridge_step_execution_flow::State::Unknown,
        bridge_step_execution_flow::State::NeedsPreview,
        bridge_step_execution_flow::State::SimulationFailed,
        bridge_step_execution_flow::State::Refused,
    ] {
        for event in bridge_step_execution_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    assert_eq!(
        reachable_count(
            bridge_step_execution_flow::State::Execute,
            bridge_step_execution_flow::State::ALL,
            bridge_step_execution_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        bridge_step_execution_flow::State::ALL.len()
    );

    assert_eq!(
        bounded_walk(
            bridge_attestation_flow::Event::ALL,
            bridge_attestation_flow::State::Awaiting,
            3,
            &|state, event| state.step(event),
        ),
        bridge_attestation_flow::Event::ALL.len().pow(3)
    );
    for event in bridge_attestation_flow::Event::ALL {
        assert_eq!(
            bridge_attestation_flow::State::ManualIntervention.step(*event),
            None
        );
    }
    assert_eq!(
        reachable_count(
            bridge_attestation_flow::State::Awaiting,
            bridge_attestation_flow::State::ALL,
            bridge_attestation_flow::Event::ALL,
            |state, event| state.step(event),
        ),
        bridge_attestation_flow::State::ALL.len()
    );
}

#[test]
fn machines_declare_no_sign_send_or_post_sign_return_edge() {
    for event in bridge_step_simulation_flow::Event::ALL {
        let name = event.name().to_ascii_lowercase();
        for forbidden in [
            "sign",
            "submit",
            "broadcast",
            "claim",
            "freeze",
            "status",
            "resend",
        ] {
            assert!(
                !name.contains(forbidden),
                "simulation machine event leaks effect vocabulary: {name}"
            );
        }
    }
    for transition in bridge_step_simulation_flow::SPEC.transitions {
        let target = transition.target;
        assert!(
            !target.contains("Sign")
                && !target.contains("Broadcast")
                && !target.contains("Submitted"),
            "simulation machine has an effect edge to {target}"
        );
    }

    let signing_stage = [
        "Execute",
        "LoadPreview",
        "ValidatePreview",
        "Resimulate",
        "ReadyToSign",
        "IdentityChecked",
        "Claimed",
    ];
    for transition in bridge_step_execution_flow::SPEC.transitions {
        if matches!(transition.from, "SignedVerified" | "Frozen" | "Submitted") {
            assert!(
                !signing_stage.contains(&transition.target),
                "post-sign state {} returns to signing stage {}",
                transition.from,
                transition.target
            );
        }
        if matches!(transition.from, "Frozen" | "Submitted") {
            assert_ne!(transition.target, "SignedVerified");
            assert_ne!(transition.target, "Claimed");
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for entry in ["lib.rs", "task.rs", "digest.rs", "status.rs", "policy.rs"] {
        let source = fs::read_to_string(root.join("src").join(entry)).unwrap();
        for token in [
            "std::time",
            "std::thread",
            "std::net",
            "std::fs",
            "std::process",
            "SystemTime",
            "Instant",
            "std::process::Command",
            "ureq",
            "reqwest",
            "openssl::",
            "tokio",
            "sleep(",
            "backoff",
        ] {
            assert!(
                !source.contains(token),
                "{entry} must not contain I/O/clock/retry token {token}"
            );
        }
    }
}

#[test]
fn list_routes_allows_exactly_four_bidirectional_native_usdc_routes() {
    let task = ListRoutesTask::new();
    let expected = [
        (BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta),
        (BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        (BridgeChain::ArbitrumOne, BridgeChain::SolanaMainnetBeta),
        (BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne),
    ];
    match task.list_routes(ListRoutesInput::All) {
        ListRoutesOutcome::Routes(routes) => {
            assert_eq!(routes.len(), 4);
            for ((source, destination), route) in expected.iter().zip(routes.iter()) {
                assert_eq!(route.source(), *source);
                assert_eq!(route.destination(), *destination);
            }
        }
        ListRoutesOutcome::UnsupportedRoute => panic!("approved routes must be listed"),
    }
    for (source, destination) in expected {
        assert_eq!(
            task.list_routes(ListRoutesInput::Route {
                source,
                destination,
            }),
            ListRoutesOutcome::Routes(approved_for_test()),
            "{source:?}->{destination:?}"
        );
    }
    for (source, destination) in [
        (BridgeChain::EthereumMainnet, BridgeChain::EthereumMainnet),
        (
            BridgeChain::SolanaMainnetBeta,
            BridgeChain::SolanaMainnetBeta,
        ),
        (BridgeChain::ArbitrumOne, BridgeChain::ArbitrumOne),
        (BridgeChain::EthereumMainnet, BridgeChain::ArbitrumOne),
        (BridgeChain::ArbitrumOne, BridgeChain::EthereumMainnet),
    ] {
        assert_eq!(
            task.list_routes(ListRoutesInput::Route {
                source,
                destination,
            }),
            ListRoutesOutcome::UnsupportedRoute,
            "{source:?}->{destination:?}"
        );
    }
}

fn approved_for_test() -> [BridgeRoute; 4] {
    [
        BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        BridgeRoute::new(BridgeChain::ArbitrumOne, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne),
    ]
}

#[test]
fn prepare_transfer_owns_recipient_quote_gaps_allowance_and_keeps_zero_effects() {
    let task = PrepareTransferTask::new();
    let route = eth_to_sol();
    let request_for = |route: BridgeRoute,
                       recipient_fact: PrepareRecipientFact,
                       fee_bound: UsdcFee|
     -> PrepareTransferRecipientInput {
        PrepareTransferRecipientInput {
            route,
            payer: payer(route),
            recipient: recipient_fact,
            amount: amount(),
            mode: BridgeMode::Standard,
            fee_bound,
        }
    };
    let quote_for = |route: BridgeRoute,
                     mode: BridgeMode,
                     fee_bound: UsdcFee,
                     protocol_fee: UsdcFee,
                     costs_known: bool|
     -> BridgeQuote {
        let currency = |chain: BridgeChain| {
            if chain.evm_chain_id().is_some() {
                NativeCurrency::Eth
            } else {
                NativeCurrency::Sol
            }
        };
        let source_fee = if costs_known {
            Fact::Known(NativeFee::new(route.source(), currency(route.source()), 1_000).unwrap())
        } else {
            Fact::Unknown(
                UnknownReason::new(UnknownReasonCode::SourceUnavailable, "fee unavailable")
                    .unwrap(),
            )
        };
        let destination_fee = if costs_known {
            Fact::Known(
                NativeFee::new(route.destination(), currency(route.destination()), 2_000).unwrap(),
            )
        } else {
            Fact::Unknown(
                UnknownReason::new(
                    UnknownReasonCode::MissingEvidence,
                    "destination fee unavailable",
                )
                .unwrap(),
            )
        };
        let approve_cost = if costs_known {
            Fact::Known(NativeFee::new(route.source(), currency(route.source()), 3_000).unwrap())
        } else {
            Fact::Unknown(
                UnknownReason::new(UnknownReasonCode::NotApplicable, "no approval cost").unwrap(),
            )
        };
        let rent = if costs_known {
            Fact::Known(SolanaRentEstimate::new(165, 2_039_280).unwrap())
        } else {
            Fact::Unknown(
                UnknownReason::new(UnknownReasonCode::MissingEvidence, "rent unavailable").unwrap(),
            )
        };
        BridgeQuote::new(
            route,
            amount(),
            mode,
            Fact::Known(protocol_fee),
            fee_bound,
            UsdcAmount::new(amount().base_units() + fee_bound.base_units()).unwrap(),
            UsdcAmount::new(amount().base_units() - fee_bound.base_units()).unwrap(),
            source_fee,
            destination_fee,
            approve_cost,
            rent,
            Timestamp::from_millis(TIME),
        )
        .unwrap()
    };
    let protocol_fee = UsdcFee::new(500_000).unwrap();

    // All-known EVM-source quote: allowance skipped answers Ready, and exact
    // approval suggestion answers ApprovalNeeded with no approve effect.
    let quote_request = match task.recipient(request_for(
        route,
        PrepareRecipientFact::Resolved(recipient(route)),
        fee_bound(),
    )) {
        PrepareTransferStep::NeedsQuote(request) => request,
        other => panic!("unexpected recipient step {other:?}"),
    };
    let all_known = quote_for(route, BridgeMode::Standard, fee_bound(), protocol_fee, true);
    let allowance_request = match task.quote(
        quote_request.clone(),
        PrepareTransferQuoteFact::Quoted(all_known.clone()),
    ) {
        PrepareTransferStep::NeedsAllowance(request) => request,
        other => panic!("unexpected quote step {other:?}"),
    };
    let ready = task.allowance(
        allowance_request.clone(),
        PrepareTransferAllowanceFact::NotRequired,
    );
    assert_eq!(ready.terminal, prepare_transfer_flow::State::Ready);
    assert_eq!(ready.approval, PrepareTransferApproval::NotRequired);
    assert!(ready.gaps.is_empty());
    assert!(ready.error.is_none());
    assert_eq!(ready.quote.as_ref(), Some(&all_known));

    let spender = evm(0x99);
    let needed = task.allowance(
        allowance_request,
        PrepareTransferAllowanceFact::Required {
            spender: spender.clone(),
            amount: amount(),
        },
    );
    assert_eq!(
        needed.terminal,
        prepare_transfer_flow::State::ApprovalNeeded
    );
    assert_eq!(
        needed.approval,
        PrepareTransferApproval::Required {
            spender: spender.clone(),
            amount: amount()
        }
    );
    assert!(needed.gaps.is_empty());
    assert!(needed.error.is_none());

    // Non-EVM source skips the allowance permit and answers Ready when the
    // quote has no known gaps, or Gaps with the unknown fact preserved.
    let sol_route = sol_to_eth();
    let sol_quote_request = match task.recipient(request_for(
        sol_route,
        PrepareRecipientFact::Resolved(recipient(sol_route)),
        fee_bound(),
    )) {
        PrepareTransferStep::NeedsQuote(request) => request,
        other => panic!("unexpected Solana recipient step {other:?}"),
    };
    let sol_known = quote_for(
        sol_route,
        BridgeMode::Standard,
        fee_bound(),
        protocol_fee,
        true,
    );
    let sol_ready = match task.quote(
        sol_quote_request.clone(),
        PrepareTransferQuoteFact::Quoted(sol_known),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected Solana quote step {other:?}"),
    };
    assert_eq!(sol_ready.terminal, prepare_transfer_flow::State::Ready);
    assert_eq!(sol_ready.approval, PrepareTransferApproval::NotApplicable);
    assert!(sol_ready.gaps.is_empty());

    let unknown_rent = quote_for(
        sol_route,
        BridgeMode::Standard,
        fee_bound(),
        protocol_fee,
        false,
    );
    let gaps = match task.quote(
        sol_quote_request,
        PrepareTransferQuoteFact::Quoted(unknown_rent),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected Solana gap step {other:?}"),
    };
    assert_eq!(gaps.terminal, prepare_transfer_flow::State::Gaps);
    assert!(
        gaps.gaps
            .iter()
            .any(|reason| reason.field() == "solanaRent" && reason.reason() == "rent unavailable")
    );
    assert!(
        gaps.quote
            .as_ref()
            .expect("quote retained")
            .solana_rent()
            .known()
            .is_none()
    );
    assert!(gaps.error.is_none());

    // Unknown allowance is an explicit gap, never zero-filled as sufficient.
    let unknown_allowance_request = match task.quote(
        quote_request.clone(),
        PrepareTransferQuoteFact::Quoted(all_known.clone()),
    ) {
        PrepareTransferStep::NeedsAllowance(request) => request,
        other => panic!("unexpected EVM quote step {other:?}"),
    };
    let unknown_allowance = task.allowance(
        unknown_allowance_request,
        PrepareTransferAllowanceFact::Unknown(
            UnknownReason::new(UnknownReasonCode::RateLimited, "allowance unavailable").unwrap(),
        ),
    );
    assert_eq!(
        unknown_allowance.terminal,
        prepare_transfer_flow::State::Gaps
    );
    assert!(matches!(
        unknown_allowance.approval,
        PrepareTransferApproval::Unknown(_)
    ));
    assert!(
        unknown_allowance
            .gaps
            .iter()
            .any(|reason| reason.field() == "allowance")
    );

    // Missing recipient/ATA refusal preserves the original error with no quote.
    let missing_ata = bridge_error_for_test(
        BridgeErrorCode::MissingAta,
        BridgeStage::Precheck,
        false,
        "create the Solana native USDC token account before burning",
    );
    let missing = match task.recipient(request_for(
        route,
        PrepareRecipientFact::Unavailable(missing_ata),
        fee_bound(),
    )) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected missing recipient step {other:?}"),
    };
    assert_eq!(
        missing.terminal,
        prepare_transfer_flow::State::MissingRecipient
    );
    assert_eq!(missing.error.unwrap().code(), BridgeErrorCode::MissingAta);
    assert!(missing.quote.is_none());

    let wrong_recipient_route = sol_to_eth();
    let wrong_recipient = match task.recipient(PrepareTransferRecipientInput {
        route: wrong_recipient_route,
        payer: payer(wrong_recipient_route),
        recipient: PrepareRecipientFact::Resolved(recipient(route)),
        amount: amount(),
        mode: BridgeMode::Standard,
        fee_bound: fee_bound(),
    }) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected wrong recipient step {other:?}"),
    };
    assert_eq!(
        wrong_recipient.terminal,
        prepare_transfer_flow::State::MissingRecipient
    );
    assert_eq!(
        wrong_recipient.error.unwrap().code(),
        BridgeErrorCode::WrongChain
    );

    // Fee bound equality with amount and wrong payer chain are refused with
    // the original error codes; fee bound one base unit above the quote
    // ceiling is refused with FeeExceeded.
    let invalid_bound = match task.recipient(request_for(
        route,
        PrepareRecipientFact::Resolved(recipient(route)),
        UsdcFee::new(amount().base_units()).unwrap(),
    )) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected fee bound step {other:?}"),
    };
    assert_eq!(
        invalid_bound.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        invalid_bound.error.unwrap().code(),
        BridgeErrorCode::InvalidFeeBound
    );

    let wrong_payer = match task.recipient(PrepareTransferRecipientInput {
        route,
        payer: ChainAccountAddress::evm(BridgeChain::ArbitrumOne, evm(0x11)).unwrap(),
        recipient: PrepareRecipientFact::Resolved(recipient(route)),
        amount: amount(),
        mode: BridgeMode::Standard,
        fee_bound: fee_bound(),
    }) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected wrong payer step {other:?}"),
    };
    assert_eq!(
        wrong_payer.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        wrong_payer.error.unwrap().code(),
        BridgeErrorCode::WrongChain
    );

    let tighter_bound = UsdcFee::new(fee_bound().base_units() - 1).unwrap();
    let tighter = quote_for(
        route,
        BridgeMode::Standard,
        tighter_bound,
        protocol_fee,
        true,
    );
    assert!(matches!(
        task.quote(
            quote_request.clone(),
            PrepareTransferQuoteFact::Quoted(tighter)
        ),
        PrepareTransferStep::NeedsAllowance(_)
    ));
    let too_high_request = match task.recipient(request_for(
        route,
        PrepareRecipientFact::Resolved(recipient(route)),
        UsdcFee::new(500_000).unwrap(),
    )) {
        PrepareTransferStep::NeedsQuote(request) => request,
        other => panic!("unexpected tighter request step {other:?}"),
    };
    let too_high_quote = quote_for(route, BridgeMode::Standard, fee_bound(), protocol_fee, true);
    let refused_ceiling = match task.quote(
        too_high_request,
        PrepareTransferQuoteFact::Quoted(too_high_quote),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected ceiling step {other:?}"),
    };
    assert_eq!(
        refused_ceiling.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        refused_ceiling.error.unwrap().code(),
        BridgeErrorCode::FeeExceeded
    );

    // Mismatched quote route/amount/mode and protocol fee above the fee bound
    // are InvalidQuote; an unavailable quote preserves its original error.
    let mismatched = quote_for(
        sol_to_eth(),
        BridgeMode::Standard,
        fee_bound(),
        protocol_fee,
        true,
    );
    let mismatched_outcome = match task.quote(
        quote_request.clone(),
        PrepareTransferQuoteFact::Quoted(mismatched),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected mismatched quote step {other:?}"),
    };
    assert_eq!(
        mismatched_outcome.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        mismatched_outcome.error.unwrap().code(),
        BridgeErrorCode::InvalidInput
    );

    let protocol_over = quote_for(
        route,
        BridgeMode::Standard,
        UsdcFee::new(400_000).unwrap(),
        protocol_fee,
        true,
    );
    let over_outcome = match task.quote(
        quote_request.clone(),
        PrepareTransferQuoteFact::Quoted(protocol_over),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected protocol fee step {other:?}"),
    };
    assert_eq!(
        over_outcome.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        over_outcome.error.unwrap().code(),
        BridgeErrorCode::FeeExceeded
    );

    let quote_error = bridge_error_for_test(
        BridgeErrorCode::FeeUnknown,
        BridgeStage::Quote,
        true,
        "re-quote after fixing the fee",
    );
    let unavailable = match task.quote(
        quote_request.clone(),
        PrepareTransferQuoteFact::Unavailable(quote_error),
    ) {
        PrepareTransferStep::Complete(outcome) => outcome,
        other => panic!("unexpected unavailable quote step {other:?}"),
    };
    assert_eq!(
        unavailable.terminal,
        prepare_transfer_flow::State::InvalidQuote
    );
    assert_eq!(
        unavailable.error.unwrap().code(),
        BridgeErrorCode::FeeUnknown
    );

    // The quote still answers the exact request after every refusal and the
    // operation never produces an approval effect or mutates inputs.
    let final_outcome = match task.quote(quote_request, PrepareTransferQuoteFact::Quoted(all_known))
    {
        PrepareTransferStep::NeedsAllowance(request) => task.allowance(
            request,
            PrepareTransferAllowanceFact::Required {
                spender: spender.clone(),
                amount: amount(),
            },
        ),
        other => panic!("unexpected final quote step {other:?}"),
    };
    assert_eq!(
        final_outcome.terminal,
        prepare_transfer_flow::State::ApprovalNeeded
    );
    assert_eq!(final_outcome.route, route);
    assert_eq!(final_outcome.amount, amount());
    assert_eq!(final_outcome.mode, BridgeMode::Standard);
    assert_eq!(final_outcome.fee_bound, fee_bound());
}

fn bridge_error_for_test(
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: &'static str,
) -> BridgeError {
    BridgeError::new(code, stage, retryable, next_action).unwrap()
}

#[test]
fn preview_ttl_boundaries_clock_regression_and_clock_window() {
    let route = eth_to_sol();
    let base = burn_ready_record(route);
    let task = BridgeTransferTask::new(
        base,
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    let binding = task.preview_binding(Some(message_id(3))).unwrap();
    let issued = Timestamp::from_millis(TIME);

    // 299999 ms and 300001 ms are refused; exactly 300000 ms is accepted.
    assert_eq!(
        build_step_preview(
            binding.clone(),
            "nonce-1",
            issued,
            Timestamp::from_millis(TIME + 299_999),
        )
        .unwrap_err()
        .code(),
        BridgeErrorCode::ConfirmationExpired
    );
    assert_eq!(
        build_step_preview(
            binding.clone(),
            "nonce-1",
            issued,
            Timestamp::from_millis(TIME + 300_001),
        )
        .unwrap_err()
        .code(),
        BridgeErrorCode::ConfirmationExpired
    );
    let preview = build_step_preview(
        binding,
        "nonce-1",
        issued,
        Timestamp::from_millis(TIME + BRIDGE_PREVIEW_TTL_MILLIS),
    )
    .unwrap();

    let verify_window = |now: i64, earlier_clock: i64| -> BridgeTaskStep {
        let mut task = BridgeTransferTask::new(
            burn_ready_record(route),
            BridgeWriteStep::Burn,
            step_account(route, BridgeWriteStep::Burn),
            BridgeRequestMode::Simulate,
            BridgeExecutionAuthority::Disabled,
        )
        .unwrap();
        task.start_simulation(Timestamp::from_millis(earlier_clock))
            .unwrap();
        let receipt = receipt_for(&preview, Some(message_id(3)), 42);
        task.simulation_ready(preview.clone(), receipt, Timestamp::from_millis(now))
            .unwrap()
    };

    assert!(matches!(
        verify_window(TIME + 299_999, TIME + 1),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { .. })
    ));
    for (now, earlier_clock) in [
        (TIME + 300_000, TIME + 1),
        (TIME + 10, TIME + 20),
        (TIME - 1, TIME - 5),
    ] {
        match verify_window(now, earlier_clock) {
            BridgeTaskStep::Terminal(report) => {
                assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
                assert_eq!(
                    report.error().unwrap().code(),
                    BridgeErrorCode::ConfirmationExpired
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[test]
fn digest_binds_every_field_and_any_change_invalidates_confirmation() {
    let route = eth_to_sol();
    let base_record = burn_ready_record(route);
    let (_, base_preview) = preview_for(
        base_record,
        BridgeWriteStep::Burn,
        Some(message_id(3)),
        "nonce-fixed",
        TIME,
    );
    let base_binding = base_preview.binding().clone();
    let issued = base_preview.issued_at();
    let expires = base_preview.expires_at();

    let mut variants: Vec<BridgeStepBinding> = Vec::new();

    variants.push(
        bind_step_binding(
            BridgeTransferId::parse("transfer-other").unwrap(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            RequestId("request-other".to_string()),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    let arb_route = BridgeRoute::new(BridgeChain::ArbitrumOne, BridgeChain::SolanaMainnetBeta);
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            arb_route,
            ChainAccountAddress::evm(BridgeChain::ArbitrumOne, evm(0x11)).unwrap(),
            ChainAccountAddress::evm(BridgeChain::ArbitrumOne, evm(0x11)).unwrap(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    let payer_other = ChainAccountAddress::evm(BridgeChain::EthereumMainnet, evm(0x13)).unwrap();
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            payer_other.clone(),
            payer_other,
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    let owner = sol(0x57);
    let other_recipient = BridgeRecipient::solana(
        SolanaUsdcRecipient::new(owner.clone(), mint(), sol(0x67), mint(), owner).unwrap(),
    )
    .unwrap();
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            other_recipient,
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            UsdcAmount::new(amount().base_units() + 1).unwrap(),
            base_binding.mode(),
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            BridgeMode::Fast,
            base_binding.fee_bound(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            UsdcFee::new(fee_bound().base_units() + 1).unwrap(),
            base_binding.message_id(),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );
    variants.push(
        bind_step_binding(
            base_binding.transfer_id().clone(),
            base_binding.source_request_id().clone(),
            base_binding.step(),
            base_binding.route(),
            base_binding.payer().clone(),
            base_binding.account().clone(),
            base_binding.recipient().clone(),
            base_binding.amount(),
            base_binding.mode(),
            base_binding.fee_bound(),
            Some(message_id(4)),
            base_binding.signer_slot(),
            base_binding.signer_scheme(),
        )
        .unwrap(),
    );

    // Receive step account binding (destination payer) changes the digest too.
    let receive_record = burn_confirmed_record(route);
    let receive_task = BridgeTransferTask::new(
        receive_record,
        BridgeWriteStep::Receive,
        step_account(route, BridgeWriteStep::Receive),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    let receive_binding_a = receive_task.preview_binding(Some(message_id(3))).unwrap();
    let receive_binding_b = bind_step_binding(
        receive_binding_a.transfer_id().clone(),
        receive_binding_a.source_request_id().clone(),
        receive_binding_a.step(),
        receive_binding_a.route(),
        receive_binding_a.payer().clone(),
        ChainAccountAddress::solana(sol(0x46)),
        receive_binding_a.recipient().clone(),
        receive_binding_a.amount(),
        receive_binding_a.mode(),
        receive_binding_a.fee_bound(),
        receive_binding_a.message_id(),
        receive_binding_a.signer_slot(),
        receive_binding_a.signer_scheme(),
    )
    .unwrap();
    let receive_preview_a =
        build_step_preview(receive_binding_a, "nonce-fixed", issued, expires).unwrap();
    let receive_preview_b =
        build_step_preview(receive_binding_b, "nonce-fixed", issued, expires).unwrap();
    assert_ne!(receive_preview_a.digest(), receive_preview_b.digest());

    for (index, variant) in variants.into_iter().enumerate() {
        let preview = build_step_preview(variant, "nonce-fixed", issued, expires).unwrap();
        assert_ne!(
            preview.digest(),
            base_preview.digest(),
            "field variant {index} must change the digest"
        );
    }

    let wrong_slot = bind_step_binding(
        base_binding.transfer_id().clone(),
        base_binding.source_request_id().clone(),
        base_binding.step(),
        base_binding.route(),
        base_binding.payer().clone(),
        base_binding.account().clone(),
        base_binding.recipient().clone(),
        base_binding.amount(),
        base_binding.mode(),
        base_binding.fee_bound(),
        base_binding.message_id(),
        SignerKeySlot::SolanaEd25519,
        SignatureScheme::Ed25519,
    );
    assert_eq!(
        wrong_slot.unwrap_err().code(),
        BridgeErrorCode::SignerIdentityMismatch
    );
    let wrong_scheme = bind_step_binding(
        base_binding.transfer_id().clone(),
        base_binding.source_request_id().clone(),
        base_binding.step(),
        base_binding.route(),
        base_binding.payer().clone(),
        base_binding.account().clone(),
        base_binding.recipient().clone(),
        base_binding.amount(),
        base_binding.mode(),
        base_binding.fee_bound(),
        base_binding.message_id(),
        SignerKeySlot::EvmEcdsa,
        SignatureScheme::Ed25519,
    );
    assert_eq!(
        wrong_scheme.unwrap_err().code(),
        BridgeErrorCode::SignerIdentityMismatch
    );

    let preview_record = record_step_preview(
        &base_preview,
        Revision::INITIAL,
        BridgePreviewState::Available,
    )
    .unwrap();
    let changed_amount = UsdcAmount::new(amount().base_units() + 1).unwrap();
    let changed_record = make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        changed_amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::BurnSimulated,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            None,
            Some(base_preview.digest()),
        ),
        not_started(BridgeWriteStep::Receive),
    );
    let mut changed_task =
        execute_task(changed_record, BridgeWriteStep::Burn, base_preview.digest());
    changed_task
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    match changed_task
        .load_preview(preview_record, Timestamp::from_millis(TIME + 10))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ConfirmationDigestMismatch
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn cross_step_digest_reuse_and_single_claim_are_rejected() {
    let route = eth_to_sol();

    let approve_base = approve_ready_record();
    let approve_task = BridgeTransferTask::new(
        approve_base.clone(),
        BridgeWriteStep::Approve,
        step_account(route, BridgeWriteStep::Approve),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    let approve_preview = approve_task
        .build_preview(None, "nonce-same", Timestamp::from_millis(TIME))
        .unwrap();
    let (_, burn_preview) = preview_for(
        burn_ready_record(route),
        BridgeWriteStep::Burn,
        Some(message_id(3)),
        "nonce-same",
        TIME,
    );
    assert_ne!(approve_preview.digest(), burn_preview.digest());

    let approve_record = record_step_preview(
        &approve_preview,
        Revision::INITIAL,
        BridgePreviewState::Available,
    )
    .unwrap();
    let burn_exec_ready = burn_simulated_record(route, approve_preview.digest());
    let mut cross = execute_task(
        burn_exec_ready,
        BridgeWriteStep::Burn,
        approve_preview.digest(),
    );
    cross
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    match cross
        .load_preview(approve_record, Timestamp::from_millis(TIME + 10))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ConfirmationDigestMismatch
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let (mut task, stored, receipt) = execute_setup(route);
    task.start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    task.load_preview(stored.clone(), Timestamp::from_millis(TIME + 10))
        .unwrap();
    task.resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    task.identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    task.claim_preview(
        claim_answer(&stored, TIME + 13),
        Timestamp::from_millis(TIME + 13),
    )
    .unwrap();
    let claimed = BridgePreviewRecord::new(
        stored.digest(),
        stored.transfer_id().clone(),
        stored.source_request_id().clone(),
        stored.step(),
        stored.route(),
        stored.amount(),
        stored.mode(),
        stored.fee_bound(),
        stored.recipient().clone(),
        stored.message_id(),
        stored.canonical_payload().to_vec(),
        stored.nonce(),
        stored.issued_at(),
        stored.expires_at(),
        Revision(1),
        BridgePreviewState::Claimed {
            claimed_at: Timestamp::from_millis(TIME + 13),
        },
    )
    .unwrap();
    let record = burn_simulated_record(route, stored.digest());
    let mut again = execute_task(record, BridgeWriteStep::Burn, stored.digest());
    again
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    match again
        .load_preview(claimed, Timestamp::from_millis(TIME + 10))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::PreviewConsumed
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn simulation_default_stops_without_signer_and_r8_fail_closed_without_digest() {
    let route = sol_to_eth();
    let base = burn_ready_record(route);
    let mut task = BridgeTransferTask::new(
        base,
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    assert_eq!(
        task.start_simulation(Timestamp::from_millis(TIME + 10))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::SimulateStep {
            step: BridgeWriteStep::Burn
        })
    );
    let preview = task
        .build_preview(Some(message_id(3)), "nonce-1", Timestamp::from_millis(TIME))
        .unwrap();
    let receipt = receipt_for(&preview, Some(message_id(3)), 42);
    let stored = match task
        .simulation_ready(preview.clone(), receipt, Timestamp::from_millis(TIME + 11))
        .unwrap()
    {
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { record }) => record,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(task.usable_digest(), None);
    assert!(task.check_fee_bound(fee_bound()).is_ok());
    let over = UsdcFee::new(fee_bound().base_units() + 1).unwrap();
    assert_eq!(
        task.check_fee_bound(over).unwrap_err().code(),
        BridgeErrorCode::FeeExceeded
    );
    let report = match task
        .preview_stored(stored, Timestamp::from_millis(TIME + 12))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Simulated);
    assert_eq!(report.submitted(), SubmittedState::False);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::BurnSimulated
    );
    assert_eq!(report.confirmation_digest(), Some(preview.digest()));
    assert_eq!(
        report.expires_at(),
        Some(Timestamp::from_millis(TIME + BRIDGE_PREVIEW_TTL_MILLIS))
    );
    assert_eq!(task.usable_digest(), Some(preview.digest()));
    assert_eq!(
        task.start_simulation(Timestamp::from_millis(TIME + 13))
            .unwrap_err()
            .code(),
        BridgeErrorCode::InvalidInput
    );

    let base = burn_ready_record(route);
    let mut unavailable = BridgeTransferTask::new(
        base,
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    unavailable
        .start_simulation(Timestamp::from_millis(TIME + 10))
        .unwrap();
    let preview2 = unavailable
        .build_preview(Some(message_id(3)), "nonce-2", Timestamp::from_millis(TIME))
        .unwrap();
    let receipt2 = receipt_for(&preview2, Some(message_id(3)), 42);
    unavailable
        .simulation_ready(preview2, receipt2, Timestamp::from_millis(TIME + 11))
        .unwrap();
    let report = match unavailable
        .preview_store_unavailable(
            BridgeError::new(
                BridgeErrorCode::PreviewUnavailable,
                BridgeStage::Store,
                false,
                "store is unavailable; no usable digest",
            )
            .unwrap(),
            Timestamp::from_millis(TIME + 12),
        )
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    assert_eq!(unavailable.usable_digest(), None);

    let no_digest_record = burn_ready_record(route);
    let mut no_digest = execute_task(
        no_digest_record,
        BridgeWriteStep::Burn,
        BridgeDigest::from_bytes([0xEE; 32]),
    );
    match no_digest
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::Refused);
            assert_eq!(report.confirmation_digest(), None);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ExecutionDisabled
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(no_digest.usable_digest(), None);

    let mut unauthorized = BridgeTransferTask::new(
        burn_ready_record(route),
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Execute(BridgeDigest::from_bytes([0x11; 32])),
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    match unauthorized
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ExecutionDisabled
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn execution_flow_confirms_once_and_unknown_forbids_automatic_reburn() {
    let route = sol_to_eth();

    let (mut task, stored, receipt) = execute_setup(route);
    assert_eq!(
        task.start_execution(Timestamp::from_millis(TIME + 10))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::LoadPreview {
            digest: stored.digest()
        })
    );
    assert_eq!(
        task.load_preview(stored.clone(), Timestamp::from_millis(TIME + 10))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::ResimulateStep {
            step: BridgeWriteStep::Burn,
            digest: stored.digest()
        })
    );
    assert_eq!(
        task.resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::CheckSignerIdentity {
            chain: BridgeChain::SolanaMainnetBeta,
            slot: SignerKeySlot::SolanaEd25519,
            scheme: SignatureScheme::Ed25519,
        })
    );
    assert_eq!(
        task.identity_verified(Timestamp::from_millis(TIME + 12))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::ClaimPreview {
            digest: stored.digest(),
            expected_revision: Revision::INITIAL,
        })
    );
    assert_eq!(
        task.claim_preview(
            claim_answer(&stored, TIME + 13),
            Timestamp::from_millis(TIME + 13)
        )
        .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::SignStep {
            step: BridgeWriteStep::Burn,
            digest: stored.digest(),
            chain: BridgeChain::SolanaMainnetBeta,
            slot: SignerKeySlot::SolanaEd25519,
            scheme: SignatureScheme::Ed25519,
        })
    );
    assert_eq!(
        task.signature_verified(Timestamp::from_millis(TIME + 14))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::PersistFrozenSignature {
            step: BridgeWriteStep::Burn,
            digest: stored.digest(),
        })
    );
    assert_eq!(
        task.frozen(Timestamp::from_millis(TIME + 15)).unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::BroadcastFrozen {
            step: BridgeWriteStep::Burn,
            digest: stored.digest(),
        })
    );
    let burn_tx = tx_for(route.source(), 0x31);
    assert_eq!(
        task.broadcast_accepted(burn_tx.clone(), Timestamp::from_millis(TIME + 16))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::CheckStepStatus {
            step: BridgeWriteStep::Burn,
            tx: burn_tx.clone(),
        })
    );
    assert_eq!(
        task.status_pending(burn_tx.clone(), Timestamp::from_millis(TIME + 17))
            .unwrap(),
        BridgeTaskStep::NextTask(BridgeTaskRequirement::CheckStepStatus {
            step: BridgeWriteStep::Burn,
            tx: burn_tx.clone(),
        })
    );
    let report = match task
        .status_confirmed(
            burn_tx.clone(),
            Some(message_id(3)),
            Some(verified(route, amount())),
            Timestamp::from_millis(TIME + 18),
        )
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Confirmed);
    assert_eq!(report.submitted(), SubmittedState::True);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::BurnConfirmed
    );
    assert_eq!(report.next_step(), Some(BridgeNextStep::WaitForAttestation));
    assert_eq!(task.record().burn().state(), BridgeStepState::Confirmed);
    assert_eq!(
        task.start_execution(Timestamp::from_millis(TIME + 20))
            .unwrap_err()
            .code(),
        BridgeErrorCode::InvalidInput
    );
    assert!(!task.contract_errors().is_empty());

    let (mut ambiguous, stored2, receipt2) = execute_setup(route);
    ambiguous
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    ambiguous
        .load_preview(stored2.clone(), Timestamp::from_millis(TIME + 10))
        .unwrap();
    ambiguous
        .resimulation_ready(receipt2, Timestamp::from_millis(TIME + 11))
        .unwrap();
    ambiguous
        .identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    ambiguous
        .claim_preview(
            claim_answer(&stored2, TIME + 13),
            Timestamp::from_millis(TIME + 13),
        )
        .unwrap();
    ambiguous
        .signature_verified(Timestamp::from_millis(TIME + 14))
        .unwrap();
    ambiguous.frozen(Timestamp::from_millis(TIME + 15)).unwrap();
    let local_tx = tx_for(route.source(), 0x32);
    let report = match ambiguous
        .broadcast_ambiguous(local_tx.clone(), Timestamp::from_millis(TIME + 16))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Unknown);
    assert_eq!(report.submitted(), SubmittedState::Unknown);
    assert_eq!(report.transfer_status(), BridgeTransferStatus::BurnUnknown);
    assert_eq!(report.next_step(), Some(BridgeNextStep::CheckStatus));
    assert_eq!(
        report.error().unwrap().code(),
        BridgeErrorCode::SubmitUnknown
    );
    assert_eq!(
        ambiguous.record().burn().state(),
        BridgeStepState::SubmitUnknown
    );
    assert_eq!(ambiguous.record().burn().tx(), Some(&local_tx));
    let updated = ambiguous.record().clone();
    let reburn = BridgeTransferTask::new(
        updated,
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    );
    assert_eq!(reburn.unwrap_err().code(), BridgeErrorCode::SubmitUnknown);
}

#[test]
fn execution_rejections_clock_regression_expiry_and_local_signature_failure() {
    let route = sol_to_eth();

    let (mut regressed, stored, _receipt) = execute_setup(route);
    regressed
        .start_execution(Timestamp::from_millis(TIME + 100))
        .unwrap();
    match regressed
        .load_preview(stored, Timestamp::from_millis(TIME + 50))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ConfirmationExpired
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let (mut valid, stored, receipt) = execute_setup(route);
    valid
        .start_execution(Timestamp::from_millis(TIME + 299_999))
        .unwrap();
    valid
        .load_preview(stored.clone(), Timestamp::from_millis(TIME + 299_999))
        .unwrap();
    valid
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 299_999))
        .unwrap();
    valid
        .identity_verified(Timestamp::from_millis(TIME + 299_999))
        .unwrap();
    valid
        .claim_preview(
            claim_answer(&stored, TIME + 299_999),
            Timestamp::from_millis(TIME + 299_999),
        )
        .unwrap();
    valid
        .signature_verified(Timestamp::from_millis(TIME + 299_999))
        .unwrap();
    valid
        .frozen(Timestamp::from_millis(TIME + 299_999))
        .unwrap();

    let (mut expired, stored, _receipt) = execute_setup(route);
    expired
        .start_execution(Timestamp::from_millis(TIME + 300_000))
        .unwrap();
    match expired
        .load_preview(stored, Timestamp::from_millis(TIME + 300_000))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ConfirmationExpired
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let (mut late_regression, stored, receipt) = execute_setup(route);
    late_regression
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    late_regression
        .load_preview(stored, Timestamp::from_millis(TIME + 10))
        .unwrap();
    late_regression
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 20))
        .unwrap();
    match late_regression
        .identity_verified(Timestamp::from_millis(TIME + 5))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => {
            assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
            assert_eq!(
                report.error().unwrap().code(),
                BridgeErrorCode::ConfirmationExpired
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let (mut invalid, stored, receipt) = execute_setup(route);
    invalid
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    invalid
        .load_preview(stored.clone(), Timestamp::from_millis(TIME + 10))
        .unwrap();
    invalid
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    invalid
        .identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    invalid
        .claim_preview(
            claim_answer(&stored, TIME + 13),
            Timestamp::from_millis(TIME + 13),
        )
        .unwrap();
    let report = match invalid
        .signature_invalid(Timestamp::from_millis(TIME + 14))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Failed);
    assert_eq!(report.submitted(), SubmittedState::False);
    assert_eq!(report.source_tx(), None);
    assert_eq!(
        report.error().unwrap().code(),
        BridgeErrorCode::InvalidSignature
    );
    assert_eq!(invalid.record().burn().state(), BridgeStepState::Failed);

    let (mut mismatch, stored, receipt) = execute_setup(route);
    mismatch
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    mismatch
        .load_preview(stored, Timestamp::from_millis(TIME + 10))
        .unwrap();
    mismatch
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    let report = match mismatch
        .identity_mismatch(Timestamp::from_millis(TIME + 12))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Rejected);
    assert_eq!(
        report.error().unwrap().code(),
        BridgeErrorCode::SignerIdentityMismatch
    );

    let (mut lost_claim, stored, receipt) = execute_setup(route);
    lost_claim
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    lost_claim
        .load_preview(stored, Timestamp::from_millis(TIME + 10))
        .unwrap();
    lost_claim
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    lost_claim
        .identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    let report = match lost_claim
        .claim_preview(
            ClaimStepPreviewAnswer::AlreadyClaimed,
            Timestamp::from_millis(TIME + 13),
        )
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::NeedsPreview);
    assert_eq!(
        report.error().unwrap().code(),
        BridgeErrorCode::PreviewConsumed
    );
}

#[test]
fn approve_and_receive_paths_cover_simulation_confirmation_and_unknown() {
    let route = eth_to_sol();

    let base = approve_ready_record();
    let mut approve = BridgeTransferTask::new(
        base,
        BridgeWriteStep::Approve,
        step_account(route, BridgeWriteStep::Approve),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    approve
        .start_simulation(Timestamp::from_millis(TIME + 10))
        .unwrap();
    let preview = approve
        .build_preview(None, "nonce-approve", Timestamp::from_millis(TIME))
        .unwrap();
    assert_eq!(preview.binding().signer_slot(), SignerKeySlot::EvmEcdsa);
    assert_eq!(preview.binding().signer_scheme(), SignatureScheme::EvmEcdsa);
    let receipt = receipt_for(&preview, None, 42);
    let stored = match approve
        .simulation_ready(preview.clone(), receipt, Timestamp::from_millis(TIME + 11))
        .unwrap()
    {
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { record }) => record,
        other => panic!("unexpected {other:?}"),
    };
    let report = match approve
        .preview_stored(stored, Timestamp::from_millis(TIME + 12))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Simulated);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::ApproveSimulated
    );
    assert_eq!(report.next_step(), Some(BridgeNextStep::Approve));

    let base = burn_confirmed_record(route);
    let mut receive = BridgeTransferTask::new(
        base,
        BridgeWriteStep::Receive,
        step_account(route, BridgeWriteStep::Receive),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    receive
        .start_simulation(Timestamp::from_millis(TIME + 10))
        .unwrap();
    let receive_preview = receive
        .build_preview(
            Some(message_id(3)),
            "nonce-receive",
            Timestamp::from_millis(TIME),
        )
        .unwrap();
    assert_eq!(
        receive_preview.binding().signer_slot(),
        SignerKeySlot::SolanaEd25519
    );
    assert_eq!(
        receive_preview.binding().signer_scheme(),
        SignatureScheme::Ed25519
    );
    let receipt = receipt_for(&receive_preview, Some(message_id(3)), 42);
    let stored = match receive
        .simulation_ready(
            receive_preview.clone(),
            receipt,
            Timestamp::from_millis(TIME + 11),
        )
        .unwrap()
    {
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { record }) => record,
        other => panic!("unexpected {other:?}"),
    };
    let report = match receive
        .preview_stored(stored, Timestamp::from_millis(TIME + 12))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Simulated);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::ReceiveSimulated
    );
    assert_eq!(report.message_id(), Some(message_id(3)));

    let base = burn_confirmed_record(route);
    let (_, preview) = preview_for(
        base,
        BridgeWriteStep::Receive,
        Some(message_id(3)),
        "nonce-receive-exec",
        TIME,
    );
    let receive_record = receive_simulated_record(route, preview.digest());
    let stored =
        record_step_preview(&preview, Revision::INITIAL, BridgePreviewState::Available).unwrap();
    let receipt = receipt_for(&preview, Some(message_id(3)), 42);
    let mut completed = execute_task(receive_record, BridgeWriteStep::Receive, preview.digest());
    completed
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    completed
        .load_preview(stored.clone(), Timestamp::from_millis(TIME + 10))
        .unwrap();
    completed
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    completed
        .identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    completed
        .claim_preview(
            claim_answer(&stored, TIME + 13),
            Timestamp::from_millis(TIME + 13),
        )
        .unwrap();
    completed
        .signature_verified(Timestamp::from_millis(TIME + 14))
        .unwrap();
    completed.frozen(Timestamp::from_millis(TIME + 15)).unwrap();
    let receive_tx = tx_for(route.destination(), 0x41);
    completed
        .broadcast_accepted(receive_tx.clone(), Timestamp::from_millis(TIME + 16))
        .unwrap();
    let report = match completed
        .status_confirmed(
            receive_tx.clone(),
            None,
            None,
            Timestamp::from_millis(TIME + 18),
        )
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Completed);
    assert_eq!(report.transfer_status(), BridgeTransferStatus::Completed);
    assert_eq!(report.submitted(), SubmittedState::True);
    assert_eq!(report.destination_tx(), Some(&receive_tx));
    assert!(report.source_tx().is_some());
    assert_eq!(report.next_step(), Some(BridgeNextStep::Complete));
    assert_eq!(
        completed.record().receive().state(),
        BridgeStepState::Confirmed
    );

    let base = burn_confirmed_record(route);
    let (_, preview) = preview_for(
        base,
        BridgeWriteStep::Receive,
        Some(message_id(3)),
        "nonce-receive-unknown",
        TIME,
    );
    let receive_record = receive_simulated_record(route, preview.digest());
    let stored =
        record_step_preview(&preview, Revision::INITIAL, BridgePreviewState::Available).unwrap();
    let receipt = receipt_for(&preview, Some(message_id(3)), 42);
    let mut unknown = execute_task(receive_record, BridgeWriteStep::Receive, preview.digest());
    unknown
        .start_execution(Timestamp::from_millis(TIME + 10))
        .unwrap();
    unknown
        .load_preview(stored.clone(), Timestamp::from_millis(TIME + 10))
        .unwrap();
    unknown
        .resimulation_ready(receipt, Timestamp::from_millis(TIME + 11))
        .unwrap();
    unknown
        .identity_verified(Timestamp::from_millis(TIME + 12))
        .unwrap();
    unknown
        .claim_preview(
            claim_answer(&stored, TIME + 13),
            Timestamp::from_millis(TIME + 13),
        )
        .unwrap();
    unknown
        .signature_verified(Timestamp::from_millis(TIME + 14))
        .unwrap();
    unknown.frozen(Timestamp::from_millis(TIME + 15)).unwrap();
    let local_tx = tx_for(route.destination(), 0x42);
    let report = match unknown
        .broadcast_ambiguous(local_tx.clone(), Timestamp::from_millis(TIME + 16))
        .unwrap()
    {
        BridgeTaskStep::Terminal(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Unknown);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::ReceiveUnknown
    );
    assert_eq!(report.destination_tx(), Some(&local_tx));
    assert_eq!(
        unknown.record().receive().state(),
        BridgeStepState::SubmitUnknown
    );
    let rebroadcast = BridgeTransferTask::new(
        unknown.record().clone(),
        BridgeWriteStep::Receive,
        step_account(route, BridgeWriteStep::Receive),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    );
    assert_eq!(
        rebroadcast.unwrap_err().code(),
        BridgeErrorCode::SubmitUnknown
    );
}

#[test]
fn attestation_status_reattest_candidate_selection_and_resume_restore() {
    let message = message_id(3);
    let reason =
        UnknownReason::new(UnknownReasonCode::PendingAttestation, "attestation pending").unwrap();
    let ready_reason = UnknownReason::new(UnknownReasonCode::MissingEvidence, "not ready").unwrap();
    let pending = IrisAttestation::new(
        message,
        IrisAttestationStatus::Pending,
        None,
        Timestamp::from_millis(TIME),
        Some(reason),
    )
    .unwrap();
    let expired = IrisAttestation::new(
        message,
        IrisAttestationStatus::Expired,
        None,
        Timestamp::from_millis(TIME),
        Some(ready_reason.clone()),
    )
    .unwrap();
    let ready = IrisAttestation::new(
        message,
        IrisAttestationStatus::Ready,
        Some(vec![1, 2, 3]),
        Timestamp::from_millis(TIME),
        None,
    )
    .unwrap();
    let unavailable = IrisAttestation::new(
        message,
        IrisAttestationStatus::Unavailable,
        None,
        Timestamp::from_millis(TIME),
        Some(ready_reason),
    )
    .unwrap();
    let mut session = BridgeAttestationSession::new();
    assert_eq!(session.next_step(), BridgeNextStep::WaitForAttestation);
    assert_eq!(
        session.advance(&pending).unwrap(),
        bridge_attestation_flow::State::Pending
    );
    assert_eq!(session.next_step(), BridgeNextStep::WaitForAttestation);
    assert!(session.request_reattest().is_err());
    assert_eq!(
        session.advance(&expired).unwrap(),
        bridge_attestation_flow::State::Expired
    );
    assert_eq!(session.next_step(), BridgeNextStep::RequestReattestation);
    assert_eq!(
        session.request_reattest().unwrap(),
        bridge_attestation_flow::State::Awaiting
    );
    assert_eq!(
        session.advance(&ready).unwrap(),
        bridge_attestation_flow::State::Ready
    );
    assert_eq!(session.next_step(), BridgeNextStep::Receive);
    assert_eq!(
        session.advance(&unavailable).unwrap(),
        bridge_attestation_flow::State::ManualIntervention
    );
    assert_eq!(session.next_step(), BridgeNextStep::ManualIntervention);
    assert!(session.advance(&pending).is_err());
    assert_eq!(session.contract_errors().len(), 1);

    let select = SelectMessageTask::new();
    let multiple = SelectMessageOutcome::SelectionRequired;
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: vec![message_id(1), message_id(2)],
            selected: None,
        }),
        multiple
    );
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: vec![message_id(1), message_id(2)],
            selected: Some(message_id(2)),
        }),
        SelectMessageOutcome::Selected(message_id(2))
    );
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: vec![message_id(1), message_id(2)],
            selected: Some(message_id(9)),
        }),
        SelectMessageOutcome::WrongMessage
    );
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: vec![message_id(1)],
            selected: None,
        }),
        SelectMessageOutcome::Selected(message_id(1))
    );
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: Vec::new(),
            selected: None,
        }),
        SelectMessageOutcome::NoCandidate
    );
    assert_eq!(
        select.run(SelectMessageInput {
            candidates: Vec::new(),
            selected: Some(message_id(1)),
        }),
        SelectMessageOutcome::NoCandidate
    );
    assert_eq!(
        select_message_flow::State::Requested.step(select_message_flow::Event::Start),
        Some(select_message_flow::State::Selecting)
    );
    assert_eq!(
        select_message_flow::State::Selecting.step(select_message_flow::Event::SelectionRequired),
        Some(select_message_flow::State::SelectionRequired)
    );

    let route = eth_to_sol();
    let ready_record = burn_confirmed_record(route);
    let plan = ResumeTransferTask::new().run(ResumeTransferInput {
        command: BridgeCommand::Resume,
        record: &ready_record,
    });
    assert_eq!(
        plan.terminal_state(),
        resume_transfer_flow::State::ReceivePossible
    );
    assert_eq!(plan.action(), BridgeResumeAction::SimulateReceive);
    assert_eq!(plan.next_step(), BridgeNextStep::Receive);
    assert!(plan.restores(BridgeWriteStep::Approve));
    assert!(plan.restores(BridgeWriteStep::Burn));
    assert!(!plan.restores(BridgeWriteStep::Receive));

    let expired_amount = amount();
    let expired_record = make_record(
        route,
        "transfer-expired",
        "request-expired",
        payer(route),
        recipient(route),
        expired_amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::AttestationExpired,
        BridgeNextStep::RequestReattestation,
        Some(tx_for(route.source(), 0x51)),
        Some(message_id(3)),
        Some(verified(route, expired_amount)),
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(tx_for(route.source(), 0x51)),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        not_started(BridgeWriteStep::Receive),
    );
    let plan = ResumeTransferTask::new().run(ResumeTransferInput {
        command: BridgeCommand::Resume,
        record: &expired_record,
    });
    assert_eq!(
        plan.terminal_state(),
        resume_transfer_flow::State::AwaitProof
    );
    assert_eq!(plan.action(), BridgeResumeAction::RequestReattestationOnly);
    assert_eq!(plan.next_step(), BridgeNextStep::RequestReattestation);
    assert!(plan.restores(BridgeWriteStep::Burn));
    assert_ne!(plan.action(), BridgeResumeAction::SimulateBurn);

    let unknown_record = make_record(
        route,
        "transfer-unknown",
        "request-unknown",
        payer(route),
        recipient(route),
        expired_amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::BurnUnknown,
        BridgeNextStep::CheckStatus,
        Some(tx_for(route.source(), 0x52)),
        None,
        None,
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::SubmitUnknown,
            Some(tx_for(route.source(), 0x52)),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        not_started(BridgeWriteStep::Receive),
    );
    let plan = ResumeTransferTask::new().run(ResumeTransferInput {
        command: BridgeCommand::Resume,
        record: &unknown_record,
    });
    assert_eq!(plan.terminal_state(), resume_transfer_flow::State::Restored);
    assert_eq!(plan.action(), BridgeResumeAction::CheckStatus);
    assert_eq!(plan.next_step(), BridgeNextStep::CheckStatus);
    assert!(!plan.restores(BridgeWriteStep::Burn));
    assert_ne!(plan.action(), BridgeResumeAction::SimulateBurn);

    let completed_amount = amount();
    let completed_record = make_record(
        route,
        "transfer-completed",
        "request-completed",
        payer(route),
        recipient(route),
        completed_amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::Completed,
        BridgeNextStep::Complete,
        Some(tx_for(route.source(), 0x53)),
        Some(message_id(3)),
        Some(verified(route, completed_amount)),
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(tx_for(route.source(), 0x53)),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Confirmed,
            Some(tx_for(route.destination(), 0x54)),
            Some(BridgeDigest::from_bytes([6; 32])),
        ),
    );
    let plan = ResumeTransferTask::new().run(ResumeTransferInput {
        command: BridgeCommand::Resume,
        record: &completed_record,
    });
    assert_eq!(plan.terminal_state(), resume_transfer_flow::State::Complete);
    assert_eq!(plan.action(), BridgeResumeAction::Complete);
    assert_eq!(plan.next_step(), BridgeNextStep::Complete);
    assert!(plan.restores(BridgeWriteStep::Approve));
    assert!(plan.restores(BridgeWriteStep::Burn));
    assert!(plan.restores(BridgeWriteStep::Receive));
}

#[test]
fn simulation_pointer_replacement_appends_history_and_claim_tracks_preview_revision() {
    let route = eth_to_sol();
    let mut first = BridgeTransferTask::new(
        burn_ready_record(route),
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    first
        .start_simulation(Timestamp::from_millis(TIME + 10))
        .unwrap();
    let preview_one = first
        .build_preview(
            Some(message_id(3)),
            "nonce-one",
            Timestamp::from_millis(TIME + 10),
        )
        .unwrap();
    let receipt_one = receipt_for(&preview_one, Some(message_id(3)), 42);
    let stored_one = match first
        .simulation_ready(
            preview_one.clone(),
            receipt_one,
            Timestamp::from_millis(TIME + 11),
        )
        .unwrap()
    {
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { record }) => record,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        first.record().burn().current_preview_digest(),
        Some(preview_one.digest())
    );
    assert!(first.record().burn().preview_history().is_empty());
    assert_eq!(first.record().burn().preview_revision(), Revision::INITIAL);
    first
        .preview_stored(stored_one, Timestamp::from_millis(TIME + 12))
        .unwrap();

    // A new simulation for the same step points at a new immutable digest and
    // keeps the old digest as history rather than rewriting it.
    let mut second = BridgeTransferTask::new(
        first.record().clone(),
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Simulate,
        BridgeExecutionAuthority::Disabled,
    )
    .unwrap();
    second
        .start_simulation(Timestamp::from_millis(TIME + 20))
        .unwrap();
    let preview_two = second
        .build_preview(
            Some(message_id(3)),
            "nonce-two",
            Timestamp::from_millis(TIME + 20),
        )
        .unwrap();
    assert_ne!(preview_one.digest(), preview_two.digest());
    let receipt_two = receipt_for(&preview_two, Some(message_id(3)), 43);
    let stored_two = match second
        .simulation_ready(
            preview_two.clone(),
            receipt_two,
            Timestamp::from_millis(TIME + 21),
        )
        .unwrap()
    {
        BridgeTaskStep::NextTask(BridgeTaskRequirement::StorePreview { record }) => record,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        second.record().burn().current_preview_digest(),
        Some(preview_two.digest())
    );
    assert_eq!(second.record().burn().preview_revision(), Revision::INITIAL);
    assert_eq!(second.record().burn().preview_history().len(), 1);
    assert_eq!(
        second.record().burn().preview_history()[0].digest(),
        preview_one.digest()
    );
    second
        .preview_stored(stored_two, Timestamp::from_millis(TIME + 22))
        .unwrap();

    // Claiming the current preview advances the step lifecycle revision so a
    // later simulation can never replace the claimed pointer.
    let mut execute = BridgeTransferTask::new(
        second.record().clone(),
        BridgeWriteStep::Burn,
        step_account(route, BridgeWriteStep::Burn),
        BridgeRequestMode::Execute(preview_two.digest()),
        BridgeExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    execute
        .start_execution(Timestamp::from_millis(TIME + 23))
        .unwrap();
    let stored_available = record_step_preview(
        &preview_two,
        Revision::INITIAL,
        BridgePreviewState::Available,
    )
    .unwrap();
    execute
        .load_preview(stored_available.clone(), Timestamp::from_millis(TIME + 23))
        .unwrap();
    let receipt_exec = receipt_for(&preview_two, Some(message_id(3)), 44);
    execute
        .resimulation_ready(receipt_exec, Timestamp::from_millis(TIME + 24))
        .unwrap();
    execute
        .identity_verified(Timestamp::from_millis(TIME + 25))
        .unwrap();
    execute
        .claim_preview(
            claim_answer(&stored_available, TIME + 26),
            Timestamp::from_millis(TIME + 26),
        )
        .unwrap();
    assert_eq!(
        execute.record().burn().preview_revision(),
        Revision(1),
        "claiming a preview advances its lifecycle revision"
    );
    assert_eq!(
        execute.record().burn().current_preview_digest(),
        Some(preview_two.digest())
    );
    assert_eq!(
        execute.record().burn().preview_history()[0].digest(),
        preview_one.digest()
    );
}

#[test]
fn check_protocol_amount_owns_amount_fee_bound_limits_and_matches_quote_fixture() {
    let task = CheckProtocolAmountTask::new();
    // Textual amount boundaries: zero, negative, over-precision, >10M and valid.
    for (text, code, reason) in [
        ("0", BridgeErrorCode::InvalidAmount, "greater than zero"),
        (
            "-1",
            BridgeErrorCode::InvalidAmount,
            "canonical positive decimal",
        ),
        (
            "1.0000001",
            BridgeErrorCode::InvalidAmount,
            "more than 6 decimal places",
        ),
        (
            "10000000000001",
            BridgeErrorCode::AmountOutOfBounds,
            "exceeds 10,000,000 USDC",
        ),
    ] {
        let outcome = task.check(CheckProtocolAmountInput::AmountText {
            text: text.to_string(),
        });
        assert_eq!(outcome.error_code, Some(code), "{text}");
        assert_eq!(outcome.terminal, check_protocol_amount_flow::State::Refused);
        assert!(outcome.amount.is_none());
        assert!(
            outcome
                .missing_reasons
                .iter()
                .any(|reason_entry| reason_entry.reason().contains(reason)),
            "{text}: {:?}",
            outcome.missing_reasons
        );
    }
    let valid = task.check(CheckProtocolAmountInput::AmountText {
        text: "100".to_string(),
    });
    assert_eq!(valid.terminal, check_protocol_amount_flow::State::Checked);
    assert_eq!(valid.base_units, Some(100_000_000));
    assert_eq!(valid.amount, Some(amount()));

    // Fee bound equality and greater than amount are refused.
    for bound in [
        UsdcFee::new(amount().base_units()).unwrap(),
        UsdcFee::new(amount().base_units() + 1).unwrap(),
    ] {
        let outcome = task.check(CheckProtocolAmountInput::Terms {
            amount: amount(),
            fee_bound: bound,
        });
        assert_eq!(outcome.error_code, Some(BridgeErrorCode::InvalidFeeBound));
        assert_eq!(outcome.terminal, check_protocol_amount_flow::State::Refused);
    }
    let terms = task.check(CheckProtocolAmountInput::Terms {
        amount: amount(),
        fee_bound: fee_bound(),
    });
    assert_eq!(terms.terminal, check_protocol_amount_flow::State::Checked);
    assert_eq!(terms.fee_bound, Some(fee_bound()));
    assert_eq!(
        terms.max_debit_base_units,
        Some(amount().base_units() + fee_bound().base_units())
    );
    assert_eq!(
        terms.min_received_base_units,
        Some(amount().base_units() - fee_bound().base_units())
    );

    // Fixture amount reject vectors stay refused through the textual amount
    // contract; quote fee/cap/max-debit cases are answered by QuoteTransfer.
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/quotes/cctp-quotes.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture_path).unwrap()).unwrap();
    for vector in fixture["vectors"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let value = &vector["value"];
        let case_kind = value["caseKind"].as_str().unwrap();
        let reason = value["expected"]["reasonCode"].as_str();
        if case_kind != "reject" {
            continue;
        }
        if matches!(
            reason,
            Some("AmountZero" | "AmountNegative" | "AmountOverPrecision" | "AmountAboveLimit")
        ) {
            let outcome = task.check(CheckProtocolAmountInput::AmountText {
                text: value["amountBaseUnits"].as_str().unwrap().to_string(),
            });
            assert_eq!(
                outcome.terminal,
                check_protocol_amount_flow::State::Refused,
                "{id}"
            );
            assert!(outcome.amount.is_none(), "{id}");
        }
    }
}

fn quote_cost_facts_for(route: BridgeRoute) -> QuoteTransferCosts {
    let currency = |chain: BridgeChain| {
        if chain.evm_chain_id().is_some() {
            NativeCurrency::Eth
        } else {
            NativeCurrency::Sol
        }
    };
    QuoteTransferCosts {
        source_native_fee: Fact::Known(
            NativeFee::new(route.source(), currency(route.source()), 1_000).unwrap(),
        ),
        destination_native_fee: Fact::Known(
            NativeFee::new(route.destination(), currency(route.destination()), 2_000).unwrap(),
        ),
        approve_cost: Fact::Known(
            NativeFee::new(route.source(), currency(route.source()), 3_000).unwrap(),
        ),
        solana_rent: Fact::Known(SolanaRentEstimate::new(165, 2_039_280).unwrap()),
    }
}

fn quote_input(
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_cap: Option<UsdcFee>,
    protocol_fee: Fact<UsdcFee>,
    fast_allowance: Fact<u64>,
) -> QuoteTransferInput {
    QuoteTransferInput {
        route,
        amount,
        mode,
        fee_cap,
        protocol_fee,
        protocol_fee_invalid: false,
        fast_allowance_base_units: fast_allowance,
        quoted_at: Timestamp::from_millis(TIME),
    }
}

fn quote_outcome_with_costs(
    input: QuoteTransferInput,
    costs: QuoteTransferCosts,
) -> QuoteTransferOutcome {
    let task = QuoteTransferTask::new();
    match task.terms(input) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(request) => task.costs(request, costs),
    }
}

fn quote_chain_from_id(id: &str) -> BridgeChain {
    match id {
        "ethereum-mainnet" => BridgeChain::EthereumMainnet,
        "arbitrum-one" => BridgeChain::ArbitrumOne,
        "solana-mainnet-beta" => BridgeChain::SolanaMainnetBeta,
        other => panic!("unknown chain id {other}"),
    }
}

fn quote_route_from_id(id: &str) -> BridgeRoute {
    let mut parts = id.split("->");
    let source = quote_chain_from_id(parts.next().expect("source chain"));
    let destination = quote_chain_from_id(parts.next().expect("destination chain"));
    BridgeRoute::new(source, destination)
}

fn quote_mode_from_str(text: &str) -> BridgeMode {
    match text {
        "standard" => BridgeMode::Standard,
        "fast" => BridgeMode::Fast,
        other => panic!("unknown mode {other}"),
    }
}

#[test]
fn quote_transfer_owns_standard_fast_modes_unknown_costs_capacity_and_matches_quote_fixture() {
    let task = QuoteTransferTask::new();
    let route = eth_to_sol();
    let amount = amount();

    // Standard mode always uses the zero protocol fee and ignores unknown
    // protocol fee/allowance facts and the fee-rate observation.
    let standard_input = quote_input(
        route,
        amount,
        BridgeMode::Standard,
        None,
        Fact::Unknown(
            UnknownReason::new(UnknownReasonCode::NotApplicable, "standard is zero fee").unwrap(),
        ),
        Fact::Unknown(
            UnknownReason::new(UnknownReasonCode::NotApplicable, "standard is zero fee").unwrap(),
        ),
    );
    let standard = quote_outcome_with_costs(standard_input, quote_cost_facts_for(route));
    assert_eq!(standard.terminal, quote_transfer_flow::State::Quote);
    assert_eq!(
        standard.protocol_fee.known().map(|fee| fee.base_units()),
        Some(0)
    );
    assert_eq!(standard.protocol_fee_base_units, Some(0));
    assert_eq!(standard.fee_bound, Some(UsdcFee::ZERO));
    assert_eq!(standard.max_debit_base_units, Some(amount.base_units()));
    assert_eq!(standard.min_received_base_units, Some(amount.base_units()));
    assert!(standard.failure.is_none());

    // Fast protocol fee is known, Fast allowance unknown -> explicit unknown
    // capacity answer (QuoteUnavailable, re-quote allowed, never zero-filled).
    let fast_unknown_allowance = quote_input(
        route,
        amount,
        BridgeMode::Fast,
        None,
        Fact::Known(UsdcFee::new(10_000).unwrap()),
        Fact::Unknown(
            UnknownReason::new(UnknownReasonCode::RateLimited, "allowance rate limited").unwrap(),
        ),
    );
    let outcome = match task.terms(fast_unknown_allowance) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("unknown allowance must stop before Costs"),
    };
    assert_eq!(
        outcome.terminal,
        quote_transfer_flow::State::WithUnknownCosts
    );
    assert_eq!(
        outcome.failure,
        Some(QuoteTransferFailure::FastAllowanceUnknown)
    );
    assert_eq!(
        outcome.error_code(),
        Some(BridgeErrorCode::QuoteUnavailable)
    );
    assert!(outcome.re_quote_allowed);
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "fastAllowance")
    );
    assert_eq!(
        outcome.protocol_fee.known().map(|fee| fee.base_units()),
        Some(10_000)
    );

    // Fast protocol fee unknown -> explicit unknown protocol fee answer with
    // the original reason retained and no zero fill.
    let unknown_reason = UnknownReason::new(
        UnknownReasonCode::SourceUnavailable,
        "Iris fee endpoint unavailable",
    )
    .unwrap();
    let unknown_fee = quote_input(
        route,
        amount,
        BridgeMode::Fast,
        None,
        Fact::Unknown(unknown_reason),
        Fact::Known(54_741_326_542_098),
    );
    let outcome = match task.terms(unknown_fee) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("unknown protocol fee must stop before Costs"),
    };
    assert_eq!(
        outcome.terminal,
        quote_transfer_flow::State::WithUnknownCosts
    );
    assert_eq!(
        outcome.failure,
        Some(QuoteTransferFailure::ProtocolFeeUnknown)
    );
    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::FeeUnknown));
    assert!(outcome.protocol_fee.known().is_none());
    assert_eq!(
        outcome
            .protocol_fee
            .unknown_reason()
            .map(|reason| reason.message().to_string()),
        Some("Iris fee endpoint unavailable".to_string())
    );
    assert_eq!(outcome.protocol_fee_base_units, None);
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "protocolFeeBaseUnits")
    );
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "minReceivedBaseUnits")
    );
    assert!(!outcome.re_quote_allowed);

    // Known costs all answer Quote; any unknown native cost answers
    // WithUnknownCosts without filling the fact with zero.
    let fast_known = quote_input(
        route,
        amount,
        BridgeMode::Fast,
        None,
        Fact::Known(UsdcFee::new(10_000).unwrap()),
        Fact::Known(54_741_326_542_098),
    );
    let quoted = quote_outcome_with_costs(fast_known.clone(), quote_cost_facts_for(route));
    assert_eq!(quoted.terminal, quote_transfer_flow::State::Quote);
    assert!(quoted.failure.is_none());
    assert_eq!(quoted.fee_bound, Some(UsdcFee::new(10_000).unwrap()));
    assert_eq!(
        quoted.max_debit_base_units,
        Some(amount.base_units() + 10_000)
    );
    assert_eq!(
        quoted.min_received_base_units,
        Some(amount.base_units() - 10_000)
    );
    let mut unknown_cost = quote_cost_facts_for(route);
    unknown_cost.solana_rent = Fact::Unknown(
        UnknownReason::new(UnknownReasonCode::MissingEvidence, "rent unavailable").unwrap(),
    );
    let quoted_unknown = quote_outcome_with_costs(fast_known, unknown_cost);
    assert_eq!(
        quoted_unknown.terminal,
        quote_transfer_flow::State::WithUnknownCosts
    );
    assert!(quoted_unknown.failure.is_none());
    assert!(
        quoted_unknown
            .costs
            .as_ref()
            .expect("costs retained")
            .solana_rent
            .known()
            .is_none()
    );

    // Protocol fee term errors are refused as InvalidAmount.
    let invalid_fee_input = QuoteTransferInput {
        protocol_fee_invalid: true,
        ..quote_input(
            route,
            amount,
            BridgeMode::Fast,
            None,
            Fact::Known(UsdcFee::ZERO),
            Fact::Known(54_741_326_542_098),
        )
    };
    let outcome = match task.terms(invalid_fee_input) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("invalid protocol fee must stop"),
    };
    assert_eq!(outcome.terminal, quote_transfer_flow::State::InvalidAmount);
    assert_eq!(outcome.failure, Some(QuoteTransferFailure::InvalidFee));
    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::InvalidFeeBound));

    // Bounds: protocol fee at amount (minimum received zero) is refused.
    let net_not_positive = quote_input(
        route,
        UsdcAmount::new(1_000_000).unwrap(),
        BridgeMode::Fast,
        Some(UsdcFee::new(1_000_000).unwrap()),
        Fact::Known(UsdcFee::new(1_000_000).unwrap()),
        Fact::Known(54_741_326_542_098),
    );
    let outcome = match task.terms(net_not_positive) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("net not positive must stop"),
    };
    assert_eq!(outcome.terminal, quote_transfer_flow::State::FeeExceeded);
    assert_eq!(
        outcome.failure,
        Some(QuoteTransferFailure::NetAmountNotPositive)
    );
    assert_eq!(
        outcome.error_code(),
        Some(BridgeErrorCode::NetAmountNotPositive)
    );
    assert_eq!(outcome.min_received_base_units, Some(0));
    assert_eq!(outcome.net_received_base_units, Some(0));
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "netReceivedBaseUnits")
    );

    // Fee cap below quoted protocol fee is refused.
    let fee_bound_below = quote_input(
        route,
        amount,
        BridgeMode::Fast,
        Some(UsdcFee::new(9_999).unwrap()),
        Fact::Known(UsdcFee::new(10_000).unwrap()),
        Fact::Known(54_741_326_542_098),
    );
    let outcome = match task.terms(fee_bound_below) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("fee cap below fee must stop"),
    };
    assert_eq!(outcome.terminal, quote_transfer_flow::State::FeeExceeded);
    assert_eq!(outcome.failure, Some(QuoteTransferFailure::InvalidFeeBound));
    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::InvalidFeeBound));
    assert_eq!(outcome.fee_bound_base_units, Some(9_999));
    assert_eq!(outcome.min_received_base_units, Some(99_990_000));
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "maxFeeBaseUnits")
    );

    // Standard zero fee with a fee cap equal to amount is refused.
    let fee_bound_equal = quote_input(
        route,
        amount,
        BridgeMode::Standard,
        Some(UsdcFee::new(amount.base_units()).unwrap()),
        Fact::Known(UsdcFee::ZERO),
        Fact::Known(0),
    );
    let outcome = match task.terms(fee_bound_equal) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("fee bound equal amount must stop"),
    };
    assert_eq!(outcome.terminal, quote_transfer_flow::State::FeeExceeded);
    assert_eq!(outcome.failure, Some(QuoteTransferFailure::InvalidFeeBound));
    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::InvalidFeeBound));
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "feeBound")
    );

    // Maximum debit above the native USDC limit is refused.
    let max_debit_over = quote_input(
        route,
        UsdcAmount::new(MAX_BRIDGE_USDC_BASE_UNITS).unwrap(),
        BridgeMode::Fast,
        None,
        Fact::Known(UsdcFee::new(1).unwrap()),
        Fact::Known(54_741_326_542_098),
    );
    let outcome = match task.terms(max_debit_over) {
        QuoteTransferStep::Complete(outcome) => outcome,
        QuoteTransferStep::NeedsCosts(_) => panic!("max debit over limit must stop"),
    };
    assert_eq!(outcome.terminal, quote_transfer_flow::State::FeeExceeded);
    assert_eq!(
        outcome.failure,
        Some(QuoteTransferFailure::MaxDebitExceeded)
    );
    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::InvalidInput));
    assert_eq!(
        outcome.max_debit_base_units,
        Some(MAX_BRIDGE_USDC_BASE_UNITS + 1)
    );
    assert!(
        outcome
            .missing_reasons
            .iter()
            .any(|reason| reason.field() == "maxDebit")
    );

    // Maximum standard amount with zero fee remains accepted.
    let max_amount = quote_input(
        route,
        UsdcAmount::new(MAX_BRIDGE_USDC_BASE_UNITS).unwrap(),
        BridgeMode::Standard,
        Some(UsdcFee::ZERO),
        Fact::Known(UsdcFee::ZERO),
        Fact::Known(0),
    );
    let outcome = quote_outcome_with_costs(max_amount, quote_cost_facts_for(route));
    assert_eq!(outcome.terminal, quote_transfer_flow::State::Quote);
    assert_eq!(
        outcome.max_debit_base_units,
        Some(MAX_BRIDGE_USDC_BASE_UNITS)
    );
    assert_eq!(
        outcome.min_received_base_units,
        Some(MAX_BRIDGE_USDC_BASE_UNITS)
    );

    // Fixture accept and reject policy cases match the original quote
    // expectations through the single QuoteTransfer owner.
    let raw_allowance = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../fixtures/bridge/raw/iris-allowance.json"),
    )
    .unwrap();
    let raw_allowance: serde_json::Value = serde_json::from_str(&raw_allowance).unwrap();
    let allowance_text = format!("{:.6}", raw_allowance["allowance"].as_f64().unwrap());
    let allowance_units: u64 = {
        let mut parts = allowance_text.split('.');
        let whole: u64 = parts.next().unwrap().parse().unwrap();
        let fraction = parts.next().unwrap();
        whole * 1_000_000 + fraction.parse::<u64>().unwrap()
    };
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/quotes/cctp-quotes.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture_path).unwrap()).unwrap();
    for vector in fixture["vectors"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let value = &vector["value"];
        let case_kind = value["caseKind"].as_str().unwrap();
        let route = quote_route_from_id(value["routeId"].as_str().unwrap());
        let mode = quote_mode_from_str(value["requestedMode"].as_str().unwrap());
        let expected_reason = value["expected"]["reasonCode"].as_str();
        match case_kind {
            "accept" => {
                let amount_units: u64 = value["amountBaseUnits"].as_str().unwrap().parse().unwrap();
                let fee_units: u64 = value["maxFeeBaseUnits"].as_str().unwrap().parse().unwrap();
                let protocol_fee_units: u64 = value["protocolFeeBaseUnits"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                let fast_allowance = if mode == BridgeMode::Fast {
                    Fact::Known(allowance_units)
                } else {
                    Fact::Known(0)
                };
                let input = quote_input(
                    route,
                    UsdcAmount::new(amount_units).unwrap(),
                    mode,
                    Some(UsdcFee::new(fee_units).unwrap()),
                    Fact::Known(UsdcFee::new(protocol_fee_units).unwrap()),
                    fast_allowance,
                );
                let outcome = quote_outcome_with_costs(input, quote_cost_facts_for(route));
                if id == "quote.accept.max-amount-fast" {
                    // 10,000,000 USDC transfer plus a positive fee exceeds the
                    // maximum debit limit.
                    assert_eq!(
                        outcome.error_code(),
                        Some(BridgeErrorCode::InvalidInput),
                        "{id}"
                    );
                    assert_eq!(outcome.max_debit_base_units, Some(amount_units + fee_units));
                    continue;
                }
                assert_eq!(outcome.terminal, quote_transfer_flow::State::Quote, "{id}");
                assert!(outcome.failure.is_none(), "{id}");
                assert_eq!(outcome.route, route);
                assert_eq!(outcome.amount.base_units(), amount_units);
                assert_eq!(outcome.mode, mode);
                assert_eq!(outcome.quoted_at, Timestamp::from_millis(TIME));
                assert_eq!(
                    outcome.protocol_fee.known().map(|fee| fee.base_units()),
                    Some(protocol_fee_units),
                    "{id}: protocol fee"
                );
                assert_eq!(outcome.fee_bound_base_units, Some(fee_units), "{id}");
                assert_eq!(
                    outcome.max_debit_base_units,
                    Some(amount_units + fee_units),
                    "{id}"
                );
                assert_eq!(
                    outcome.min_received_base_units,
                    Some(amount_units - fee_units),
                    "{id}"
                );
                assert_eq!(
                    outcome.net_received_base_units,
                    Some(
                        value["netReceivedBaseUnits"]
                            .as_str()
                            .unwrap()
                            .parse()
                            .unwrap()
                    ),
                    "{id}"
                );
                assert!(expected_reason.is_none());
            }
            "reject" => match expected_reason {
                Some("NetNotPositive" | "FeeBoundBelowQuotedFee") => {
                    let amount_units: u64 =
                        value["amountBaseUnits"].as_str().unwrap().parse().unwrap();
                    let fee_units: u64 =
                        value["maxFeeBaseUnits"].as_str().unwrap().parse().unwrap();
                    let protocol_fee_units: u64 = value["protocolFeeBaseUnits"]
                        .as_str()
                        .unwrap()
                        .parse()
                        .unwrap();
                    let input = quote_input(
                        route,
                        UsdcAmount::new(amount_units).unwrap(),
                        mode,
                        Some(UsdcFee::new(fee_units).unwrap()),
                        Fact::Known(UsdcFee::new(protocol_fee_units).unwrap()),
                        Fact::Known(allowance_units),
                    );
                    let outcome = match task.terms(input) {
                        QuoteTransferStep::Complete(outcome) => outcome,
                        QuoteTransferStep::NeedsCosts(_) => panic!("{id}: must be refused"),
                    };
                    let expected_code = if expected_reason == Some("NetNotPositive") {
                        BridgeErrorCode::NetAmountNotPositive
                    } else {
                        BridgeErrorCode::InvalidFeeBound
                    };
                    assert_eq!(outcome.error_code(), Some(expected_code), "{id}");
                }
                Some("FastAllowanceInsufficient") => {
                    let amount_units: u64 =
                        value["amountBaseUnits"].as_str().unwrap().parse().unwrap();
                    let available: u64 = value["fastAllowance"]["allowanceBaseUnits"]
                        .as_str()
                        .unwrap()
                        .parse()
                        .unwrap();
                    let protocol_fee_units: u64 = value["protocolFeeBaseUnits"]
                        .as_str()
                        .unwrap()
                        .parse()
                        .unwrap();
                    let input = quote_input(
                        route,
                        UsdcAmount::new(amount_units).unwrap(),
                        mode,
                        None,
                        Fact::Known(UsdcFee::new(protocol_fee_units).unwrap()),
                        Fact::Known(available),
                    );
                    let outcome = match task.terms(input) {
                        QuoteTransferStep::Complete(outcome) => outcome,
                        QuoteTransferStep::NeedsCosts(_) => panic!("{id}: must be refused"),
                    };
                    assert_eq!(
                        outcome.terminal,
                        quote_transfer_flow::State::CapacityInsufficient,
                        "{id}"
                    );
                    assert_eq!(
                        outcome.failure,
                        Some(QuoteTransferFailure::CapacityInsufficient)
                    );
                    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::FeeExceeded));
                    let expected_alternatives: Vec<String> = value["alternatives"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|entry| entry.as_str().unwrap().to_string())
                        .collect();
                    assert_eq!(outcome.alternatives, expected_alternatives);
                    assert!(outcome.re_quote_allowed);
                    assert!(
                        outcome
                            .missing_reasons
                            .iter()
                            .any(|reason| reason.field() == "fastAllowance")
                    );
                }
                Some("ProtocolFeeUnknown") => {
                    let amount_units: u64 =
                        value["amountBaseUnits"].as_str().unwrap().parse().unwrap();
                    let failure = value["feeSchedule"]["failureReason"]
                        .as_str()
                        .unwrap()
                        .to_string();
                    let unknown =
                        UnknownReason::new(UnknownReasonCode::SourceUnavailable, failure.clone())
                            .unwrap();
                    let input = quote_input(
                        route,
                        UsdcAmount::new(amount_units).unwrap(),
                        mode,
                        None,
                        Fact::Unknown(unknown),
                        Fact::Known(allowance_units),
                    );
                    let outcome = match task.terms(input) {
                        QuoteTransferStep::Complete(outcome) => outcome,
                        QuoteTransferStep::NeedsCosts(_) => panic!("{id}: must stop early"),
                    };
                    assert_eq!(
                        outcome.terminal,
                        quote_transfer_flow::State::WithUnknownCosts
                    );
                    assert_eq!(
                        outcome.failure,
                        Some(QuoteTransferFailure::ProtocolFeeUnknown)
                    );
                    assert_eq!(outcome.error_code(), Some(BridgeErrorCode::FeeUnknown));
                    assert!(outcome.protocol_fee.known().is_none());
                    assert_eq!(
                        outcome
                            .protocol_fee
                            .unknown_reason()
                            .map(|reason| reason.message().to_string()),
                        Some(failure)
                    );
                    assert_eq!(outcome.protocol_fee_base_units, None);
                    assert!(
                        outcome
                            .missing_reasons
                            .iter()
                            .any(|reason| reason.field() == "protocolFeeBaseUnits")
                    );
                    assert!(
                        outcome
                            .missing_reasons
                            .iter()
                            .any(|reason| reason.field() == "minReceivedBaseUnits")
                    );
                }
                _ => {}
            },
            _ => {}
        }
    }
}

#[test]
fn approve_operation_owns_intent_skip_gate_and_reissue_report() {
    let route = eth_to_sol();
    let base = approve_ready_record();
    let task = ApproveTask::new();
    let record = task
        .run(ApproveInput::Intent {
            transfer_id: base.transfer_id().clone(),
            source_request_id: base.source_request_id().clone(),
            route,
            payer: base.payer().clone(),
            recipient: base.recipient().clone(),
            allowance: base.amount(),
            now: Timestamp::from_millis(TIME),
        })
        .into_record()
        .unwrap();
    assert_eq!(record.status(), BridgeTransferStatus::ApproveSkipped);
    assert_eq!(record.next_step(), BridgeNextStep::Burn);
    assert_eq!(record.approve().state(), BridgeStepState::NotStarted);
    assert_eq!(record.burn().state(), BridgeStepState::NotStarted);
    assert_eq!(record.receive().state(), BridgeStepState::NotStarted);

    let sol_source = BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet);
    let refused = task.run(ApproveInput::Intent {
        transfer_id: base.transfer_id().clone(),
        source_request_id: base.source_request_id().clone(),
        route: sol_source,
        payer: ChainAccountAddress::solana(sol(0x12)),
        recipient: base.recipient().clone(),
        allowance: base.amount(),
        now: Timestamp::from_millis(TIME),
    });
    assert_eq!(refused.terminal_state(), approve_flow::State::Refused);
    assert_eq!(
        refused.into_record().unwrap_err().code(),
        BridgeErrorCode::InvalidInput
    );

    let skipped = task.run(ApproveInput::Allowance {
        record: &base,
        step_account: &base.payer().clone(),
        sufficient: true,
        now: Timestamp::from_millis(TIME + 1),
    });
    let report = match skipped {
        ApproveOutcome::Skipped(report) => report,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(report.step_result(), BridgeStepResult::Completed);
    assert_eq!(report.submitted(), SubmittedState::False);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::ApproveSkipped
    );
    assert_eq!(report.next_step(), Some(BridgeNextStep::Burn));
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert_eq!(
        report.warnings(),
        &["approval skipped: existing allowance covers the requested amount".to_string()]
    );
    assert!(report.missing_reasons().iter().any(|reason| {
        reason.field() == "confirmationDigest"
            && reason.reason() == "approval skipped; no preview digest is issued"
    }));
    assert!(report.missing_reasons().iter().any(|reason| {
        reason.field() == "expiresAt"
            && reason.reason() == "approval skipped; no preview expiry is issued"
    }));

    let payer = base.payer().clone();
    let preview = task
        .run(ApproveInput::Allowance {
            record: &base,
            step_account: &payer,
            sufficient: false,
            now: Timestamp::from_millis(TIME + 2),
        })
        .into_preview_task()
        .unwrap();
    assert_eq!(preview.step_kind(), BridgeWriteStep::Approve);
    assert_eq!(preview.request_mode(), BridgeRequestMode::Simulate);

    let digest = BridgeDigest::from_bytes([7; 32]);
    let execute = task
        .run(ApproveInput::Gate {
            record: &base,
            step_account: &payer,
            digest,
            replaceable: false,
        })
        .into_gate_task()
        .unwrap();
    assert!(matches!(
        execute,
        uniclaviger_component_bridge_transfer::ApproveGateTask::Execute(_)
    ));

    let simulated = make_record(
        route,
        "transfer-approve-001",
        "request-approve-001",
        base.payer().clone(),
        base.recipient().clone(),
        base.amount(),
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::ApproveSimulated,
        BridgeNextStep::Approve,
        None,
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::Simulated,
            None,
            Some(BridgeDigest::from_bytes([8; 32])),
        ),
        not_started(BridgeWriteStep::Burn),
        not_started(BridgeWriteStep::Receive),
    );
    let reissue = task
        .run(ApproveInput::Gate {
            record: &simulated,
            step_account: &payer,
            digest,
            replaceable: true,
        })
        .into_gate_task()
        .unwrap();
    assert!(matches!(
        reissue,
        uniclaviger_component_bridge_transfer::ApproveGateTask::Reissue(_)
    ));

    let reissued = task
        .run(ApproveInput::ReissueReport {
            fresh: report,
            old_digest: digest,
        })
        .into_report()
        .unwrap();
    assert_eq!(reissued.step_result(), BridgeStepResult::NeedsPreview);
    assert_eq!(reissued.submitted(), SubmittedState::False);
    assert_eq!(
        reissued.error().unwrap().code(),
        BridgeErrorCode::ConfirmationDigestMismatch
    );
    assert_eq!(reissued.next_step(), Some(BridgeNextStep::Burn));
}

#[test]
fn burn_operation_owns_intent_allowance_gate_and_reissue_report() {
    let task = BurnTask::new();
    let route = eth_to_sol();
    let base = burn_ready_record(route);
    let record = task
        .run(BurnInput::Intent {
            transfer_id: base.transfer_id().clone(),
            source_request_id: base.source_request_id().clone(),
            route,
            payer: base.payer().clone(),
            recipient: base.recipient().clone(),
            amount: base.amount(),
            mode: base.mode(),
            fee_bound: base.fee_bound(),
            allowance: BurnAllowanceDecision::Skipped,
            now: Timestamp::from_millis(TIME),
        })
        .into_record()
        .unwrap();
    assert_eq!(record.status(), BridgeTransferStatus::ApproveSkipped);
    assert_eq!(record.next_step(), BridgeNextStep::Burn);
    assert_eq!(record.approve().state(), BridgeStepState::Skipped);
    assert_eq!(record.burn().state(), BridgeStepState::NotStarted);
    assert_eq!(record.receive().state(), BridgeStepState::NotStarted);
    assert_eq!(record.amount(), base.amount());
    assert_eq!(record.fee_bound(), base.fee_bound());

    let sol_route = sol_to_eth();
    let sol_base = burn_ready_record(sol_route);
    let sol_record = task
        .run(BurnInput::Intent {
            transfer_id: sol_base.transfer_id().clone(),
            source_request_id: sol_base.source_request_id().clone(),
            route: sol_route,
            payer: sol_base.payer().clone(),
            recipient: sol_base.recipient().clone(),
            amount: sol_base.amount(),
            mode: sol_base.mode(),
            fee_bound: sol_base.fee_bound(),
            allowance: BurnAllowanceDecision::NotRequired,
            now: Timestamp::from_millis(TIME),
        })
        .into_record()
        .unwrap();
    assert_eq!(sol_record.approve().state(), BridgeStepState::Skipped);

    for (allowance, code) in [
        (
            BurnAllowanceDecision::ExactAmount,
            BridgeErrorCode::ApprovalRequired,
        ),
        (
            BurnAllowanceDecision::UnsupportedSource,
            BridgeErrorCode::UnsupportedNetwork,
        ),
        (
            BurnAllowanceDecision::WrongSpender,
            BridgeErrorCode::WrongMint,
        ),
    ] {
        let refused = task.run(BurnInput::Intent {
            transfer_id: base.transfer_id().clone(),
            source_request_id: base.source_request_id().clone(),
            route,
            payer: base.payer().clone(),
            recipient: base.recipient().clone(),
            amount: base.amount(),
            mode: base.mode(),
            fee_bound: base.fee_bound(),
            allowance,
            now: Timestamp::from_millis(TIME),
        });
        assert_eq!(refused.terminal_state(), burn_flow::State::Refused);
        let error = refused.into_record().unwrap_err();
        assert_eq!(error.code(), code);
        assert_eq!(error.stage(), BridgeStage::Burn);
        assert!(!error.retryable());
    }

    let payer = base.payer().clone();
    let preview = task
        .run(BurnInput::Preview {
            record: &base,
            step_account: &payer,
        })
        .into_preview_task()
        .unwrap();
    assert_eq!(preview.step_kind(), BridgeWriteStep::Burn);
    assert_eq!(preview.request_mode(), BridgeRequestMode::Simulate);

    let digest = BridgeDigest::from_bytes([7; 32]);
    let execute = task
        .run(BurnInput::Gate {
            record: &base,
            step_account: &payer,
            digest,
            replaceable: false,
        })
        .into_gate_task()
        .unwrap();
    match execute {
        BurnGateTask::Execute(execution) => {
            assert!(!execution.requires_event_account());
            assert_eq!(execution.task().step_kind(), BridgeWriteStep::Burn);
            assert_eq!(
                execution.task().request_mode(),
                BridgeRequestMode::Execute(digest)
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let sol_payer = sol_base.payer().clone();
    let sol_execute = task
        .run(BurnInput::Gate {
            record: &sol_base,
            step_account: &sol_payer,
            digest,
            replaceable: false,
        })
        .into_gate_task()
        .unwrap();
    match sol_execute {
        BurnGateTask::Execute(execution) => {
            assert!(execution.requires_event_account());
            assert_eq!(execution.into_task().step_kind(), BridgeWriteStep::Burn);
        }
        other => panic!("unexpected {other:?}"),
    }

    let simulated = burn_simulated_record(route, BridgeDigest::from_bytes([8; 32]));
    let reissue = task
        .run(BurnInput::Gate {
            record: &simulated,
            step_account: &simulated.payer().clone(),
            digest,
            replaceable: true,
        })
        .into_gate_task()
        .unwrap();
    match reissue {
        BurnGateTask::Reissue(task) => {
            assert_eq!(task.request_mode(), BridgeRequestMode::Simulate);
        }
        other => panic!("unexpected {other:?}"),
    }

    let fresh = BridgeReport::new(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some(base.transfer_id().clone()),
        Some(route),
        Some(base.mode()),
        Some(base.amount()),
        None,
        None,
        None,
        Some(message_id(5)),
        None,
        Some(digest),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        Vec::new(),
        vec![
            BridgeFieldReason::new("quote", "not present for this result").unwrap(),
            BridgeFieldReason::new("sourceTx", "not present for this result").unwrap(),
            BridgeFieldReason::new("destinationTx", "not present for this result").unwrap(),
            BridgeFieldReason::new("attestation", "not present for this result").unwrap(),
        ],
        Timestamp::from_millis(TIME),
    )
    .unwrap();
    let reissued = task
        .run(BurnInput::ReissueReport {
            fresh,
            old_digest: digest,
        })
        .into_report()
        .unwrap();
    assert_eq!(reissued.step_result(), BridgeStepResult::NeedsPreview);
    assert_eq!(reissued.submitted(), SubmittedState::False);
    assert_eq!(
        reissued.error().unwrap().code(),
        BridgeErrorCode::ConfirmationDigestMismatch
    );
    assert_eq!(reissued.next_step(), Some(BridgeNextStep::Burn));
}

#[test]
fn receive_operation_owns_intent_gate_and_reissue_report() {
    let task = ReceiveTask::new();
    let route = eth_to_sol();
    let base = burn_confirmed_record(route);
    let payer = step_account(route, BridgeWriteStep::Receive);
    let intent = task
        .run(ReceiveInput::Intent {
            record: &base,
            destination: route.destination(),
            payer: &payer,
            message_id: None,
        })
        .into_intent()
        .unwrap();
    assert_eq!(intent.effective_message_id(), message_id(3));

    let selected = task
        .run(ReceiveInput::Intent {
            record: &base,
            destination: route.destination(),
            payer: &payer,
            message_id: Some(message_id(3)),
        })
        .into_intent()
        .unwrap();
    assert_eq!(selected.effective_message_id(), message_id(3));

    let wrong_destination = task.run(ReceiveInput::Intent {
        record: &base,
        destination: route.source(),
        payer: &payer,
        message_id: None,
    });
    assert_eq!(
        wrong_destination.terminal_state(),
        receive_flow::State::Refused
    );
    let error = wrong_destination.into_intent().unwrap_err();
    assert_eq!(error.code(), BridgeErrorCode::WrongChain);
    assert_eq!(error.stage(), BridgeStage::Receive);

    let wrong_payer = task.run(ReceiveInput::Intent {
        record: &base,
        destination: route.destination(),
        payer: &base.payer(),
        message_id: None,
    });
    let error = wrong_payer.into_intent().unwrap_err();
    assert_eq!(error.code(), BridgeErrorCode::WrongChain);

    let wrong_message = task.run(ReceiveInput::Intent {
        record: &base,
        destination: route.destination(),
        payer: &payer,
        message_id: Some(message_id(9)),
    });
    assert_eq!(wrong_message.terminal_state(), receive_flow::State::Refused);
    let error = wrong_message.into_intent().unwrap_err();
    assert_eq!(error.code(), BridgeErrorCode::MessageMismatch);

    let preview = task
        .run(ReceiveInput::Preview {
            record: &base,
            step_account: &payer,
        })
        .into_preview_task()
        .unwrap();
    assert_eq!(preview.step_kind(), BridgeWriteStep::Receive);
    assert_eq!(preview.request_mode(), BridgeRequestMode::Simulate);

    let digest = BridgeDigest::from_bytes([7; 32]);
    let execute = task
        .run(ReceiveInput::Gate {
            record: &base,
            step_account: &payer,
            digest,
            replaceable: false,
        })
        .into_gate_task()
        .unwrap();
    match execute {
        ReceiveGateTask::Execute(task) => {
            assert_eq!(task.step_kind(), BridgeWriteStep::Receive);
            assert_eq!(task.request_mode(), BridgeRequestMode::Execute(digest));
        }
        other => panic!("unexpected {other:?}"),
    }

    let simulated = receive_simulated_record(route, BridgeDigest::from_bytes([8; 32]));
    let reissue = task
        .run(ReceiveInput::Gate {
            record: &simulated,
            step_account: &payer,
            digest,
            replaceable: true,
        })
        .into_gate_task()
        .unwrap();
    match reissue {
        ReceiveGateTask::Reissue(task) => {
            assert_eq!(task.request_mode(), BridgeRequestMode::Simulate);
        }
        other => panic!("unexpected {other:?}"),
    }

    let fresh = BridgeReport::new(
        BridgeCommand::Receive,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::ReceiveSimulated,
        Some(base.transfer_id().clone()),
        Some(route),
        Some(base.mode()),
        Some(base.amount()),
        None,
        Some(tx_for(route.source(), 0x21)),
        None,
        Some(message_id(3)),
        None,
        Some(digest),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Receive),
        None,
        Vec::new(),
        vec![
            BridgeFieldReason::new("quote", "not present for this result").unwrap(),
            BridgeFieldReason::new("destinationTx", "not present for this result").unwrap(),
            BridgeFieldReason::new("attestation", "not present for this result").unwrap(),
        ],
        Timestamp::from_millis(TIME),
    )
    .unwrap();
    let reissued = task
        .run(ReceiveInput::ReissueReport {
            fresh,
            old_digest: digest,
        })
        .into_report()
        .unwrap();
    assert_eq!(reissued.step_result(), BridgeStepResult::NeedsPreview);
    assert_eq!(reissued.submitted(), SubmittedState::False);
    assert_eq!(
        reissued.error().unwrap().code(),
        BridgeErrorCode::ConfirmationDigestMismatch
    );
    assert_eq!(reissued.next_step(), Some(BridgeNextStep::Receive));

    // Wrong conversion answers are contract violations, not fabricated outcomes.
    let outcome = ReceiveOutcome::Intent(intent);
    assert!(outcome.into_preview_task().is_err());
}

#[test]
fn resolve_evidence_owns_record_observation_status_and_proof_answers() {
    let task = ResolveEvidenceTask::new();
    let route = eth_to_sol();
    let record = burn_confirmed_record(route);
    let matched = task.run(ResolveEvidenceInput::Record {
        record: &record,
        asset: asset(route),
    });
    let ResolveEvidenceOutcome::Matched(ResolvedEvidence::Record(resolved)) = matched else {
        panic!("record evidence must match");
    };
    assert_eq!(resolved.recorded_message_id, Some(message_id(3)));
    assert_eq!(resolved.effective_message_id, Some(message_id(3)));
    assert_eq!(resolved.source_step, Some(BridgeWriteStep::Burn));
    assert!(resolved.source_tx.is_some());
    assert_eq!(resolved.payer, record.payer().clone());

    let recipient = recipient(route);
    let solana_recipient = match recipient.address() {
        BridgeRecipientAddress::Solana(recipient) => recipient,
        _ => unreachable!("Ethereum to Solana fixture recipient"),
    };
    let observed = ObservedMessageEvidence {
        message_id: message_id(4),
        source_domain: route.source_domain(),
        destination_domain: route.destination_domain(),
        asset: asset(route),
        amount: amount(),
        payer: payer(route),
        mint_recipient: solana_recipient.ata().bytes(),
        solana_recipient: Some(solana_recipient),
    };
    assert!(matches!(
        task.run(ResolveEvidenceInput::Observe {
            observed: &observed,
            expectation: None,
        }),
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Message(_))
    ));
    let mismatch = EvidenceExpectation {
        verified: None,
        payer: None,
        message_id: Some(message_id(9)),
    };
    assert_eq!(
        task.run(ResolveEvidenceInput::Observe {
            observed: &observed,
            expectation: Some(&mismatch),
        }),
        ResolveEvidenceOutcome::IdentityMismatch
    );
    let invalid_observed = ObservedMessageEvidence {
        solana_recipient: None,
        ..observed.clone()
    };
    assert_eq!(
        task.run(ResolveEvidenceInput::Observe {
            observed: &invalid_observed,
            expectation: None,
        }),
        ResolveEvidenceOutcome::InvalidAttestation
    );

    let now = Timestamp::from_millis(TIME);
    let pending = task.run(ResolveEvidenceInput::Status {
        record: &record,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::PendingVerification(ResolvedEvidence::Status(pending)) = pending
    else {
        panic!("missing proof observation must stay pending verification");
    };
    assert!(!pending.complete);
    assert!(pending.proof_request.is_some());

    let ready = ObservedProofEvidence {
        state: ProofEvidenceState::Ready,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let matched_status = task.run(ResolveEvidenceInput::Status {
        record: &record,
        source: None,
        proof: Some(&ready),
        destination: None,
        now,
    });
    assert!(matches!(
        matched_status,
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Status(resolution))
            if resolution.complete
                && resolution.report_status == BridgeTransferStatus::AttestationReady
                && resolution.next_step == BridgeNextStep::Receive
    ));

    let refused = ObservedProofEvidence {
        state: ProofEvidenceState::Refused,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let conflicting = task.run(ResolveEvidenceInput::Status {
        record: &record,
        source: None,
        proof: Some(&refused),
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::Conflicting(ResolvedEvidence::Status(conflicting)) = conflicting
    else {
        panic!("refused proof must be conflicting/invalid evidence");
    };
    assert_eq!(
        conflicting.error.as_ref().map(BridgeError::code),
        Some(BridgeErrorCode::InvalidAttestation)
    );
    assert_eq!(
        conflicting.report_status,
        BridgeTransferStatus::ManualIntervention
    );
}

fn record_with_last_known(
    record: &BridgeTransferRecord,
    facts: Vec<LastKnownFact>,
) -> BridgeTransferRecord {
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        record.status(),
        record.next_step(),
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        facts,
        record.updated_at(),
    )
    .unwrap()
}

#[test]
fn resolve_evidence_owns_credit_evidence_and_consumed_without_credit_stays_pending() {
    let task = ResolveEvidenceTask::new();
    let route = eth_to_sol();
    let now = Timestamp::from_millis(TIME);
    let base = burn_confirmed_record(route);
    let third_party_tx = tx_for(route.destination(), 0x52);
    let credited = record_with_last_known(
        &base,
        vec![
            LastKnownFact::new("destinationConsumed", "true", now).unwrap(),
            LastKnownFact::new("destinationCreditEvidence", "true", now).unwrap(),
            LastKnownFact::new(
                "destinationThirdPartyTx",
                SignatureBytes::from_bytes([0x52; 64]).to_base58(),
                now,
            )
            .unwrap(),
        ],
    );
    let credited_outcome = task.run(ResolveEvidenceInput::Status {
        record: &credited,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::Matched(ResolvedEvidence::Status(credited_resolution)) =
        credited_outcome
    else {
        panic!("credited third-party completion must match");
    };
    assert_eq!(
        credited_resolution.report_status,
        BridgeTransferStatus::Completed
    );
    assert_eq!(credited_resolution.next_step, BridgeNextStep::Complete);
    assert_eq!(credited_resolution.step_result, BridgeStepResult::Completed);
    assert_eq!(credited_resolution.submitted, SubmittedState::True);
    assert_eq!(
        credited_resolution.destination_tx,
        Some(third_party_tx.clone())
    );
    assert!(!credited_resolution.conflicting);
    assert!(credited_resolution.error.is_none());
    assert!(credited_resolution.proof_request.is_none());
    assert_eq!(
        credited_resolution.warnings,
        vec![
            "message already consumed on the destination chain by a third party; verified destination credit evidence; do not resend"
                .to_string()
        ]
    );
    assert_eq!(credited_resolution.record_transitions.len(), 1);
    let transitioned = &credited_resolution.record_transitions[0].record;
    assert_eq!(transitioned.status(), BridgeTransferStatus::Completed);
    assert_eq!(transitioned.receive().state(), BridgeStepState::Confirmed);
    assert_eq!(transitioned.receive().tx(), Some(&third_party_tx));

    let consumed_missing_credit = record_with_last_known(
        &base,
        vec![LastKnownFact::new("destinationConsumed", "true", now).unwrap()],
    );
    let missing_outcome = task.run(ResolveEvidenceInput::Status {
        record: &consumed_missing_credit,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::PendingVerification(ResolvedEvidence::Status(missing_resolution)) =
        missing_outcome
    else {
        panic!("consumed without credit evidence must stay pending verification");
    };
    assert_eq!(
        missing_resolution.report_status,
        BridgeTransferStatus::ManualIntervention
    );
    assert_eq!(
        missing_resolution.next_step,
        BridgeNextStep::ManualIntervention
    );
    assert_eq!(missing_resolution.step_result, BridgeStepResult::Pending);
    assert_eq!(missing_resolution.submitted, SubmittedState::False);
    assert_eq!(missing_resolution.destination_tx, None);
    assert!(!missing_resolution.conflicting);
    assert!(missing_resolution.proof_request.is_none());
    assert!(missing_resolution.record_transitions.is_empty());
    assert_eq!(
        missing_resolution.error.as_ref().map(BridgeError::code),
        Some(BridgeErrorCode::ManualIntervention)
    );
    assert_eq!(
        missing_resolution.warnings,
        vec![
            "message already consumed but destination credit evidence is missing; verify manually"
                .to_string()
        ]
    );

    let credit_without_tx = record_with_last_known(
        &base,
        vec![
            LastKnownFact::new("destinationConsumed", "true", now).unwrap(),
            LastKnownFact::new("destinationCreditEvidence", "true", now).unwrap(),
        ],
    );
    let no_tx_outcome = task.run(ResolveEvidenceInput::Status {
        record: &credit_without_tx,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::Conflicting(ResolvedEvidence::Status(no_tx_resolution)) =
        no_tx_outcome
    else {
        panic!("credit evidence without the third-party transaction must be conflicting");
    };
    assert!(no_tx_resolution.conflicting);
    assert_eq!(no_tx_resolution.destination_tx, None);
    assert_eq!(
        no_tx_resolution.report_status,
        BridgeTransferStatus::ManualIntervention
    );
    assert_eq!(
        no_tx_resolution.next_step,
        BridgeNextStep::ManualIntervention
    );
    assert_eq!(
        no_tx_resolution.error.as_ref().map(BridgeError::code),
        Some(BridgeErrorCode::ManualIntervention)
    );
    assert_eq!(
        no_tx_resolution.warnings,
        vec![
            "message already consumed but destination credit evidence is missing; verify manually"
                .to_string()
        ]
    );
    assert!(no_tx_resolution.record_transitions.is_empty());

    let own_receive_tx = tx_for(route.destination(), 0x53);
    let amount = amount();
    let completed_own = make_record(
        route,
        "transfer-burn-001",
        "request-burn-001",
        payer(route),
        recipient(route),
        amount,
        BridgeMode::Standard,
        fee_bound(),
        BridgeTransferStatus::Completed,
        BridgeNextStep::Complete,
        Some(tx_for(route.source(), 0x21)),
        Some(message_id(3)),
        Some(verified(route, amount)),
        approve_skipped(),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(tx_for(route.source(), 0x21)),
            Some(BridgeDigest::from_bytes([4; 32])),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Confirmed,
            Some(own_receive_tx.clone()),
            None,
        ),
    );
    let own_outcome = task.run(ResolveEvidenceInput::Status {
        record: &completed_own,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    let ResolveEvidenceOutcome::Matched(ResolvedEvidence::Status(own_resolution)) = own_outcome
    else {
        panic!("confirmed receive completion must match");
    };
    assert_eq!(
        own_resolution.report_status,
        BridgeTransferStatus::Completed
    );
    assert_eq!(own_resolution.next_step, BridgeNextStep::Complete);
    assert_eq!(own_resolution.destination_tx, Some(own_receive_tx));
    assert!(own_resolution.warnings.is_empty());
    assert!(!own_resolution.conflicting);
}

#[test]
fn inspect_transfer_and_refresh_proof_share_progress_status_recommendation_and_proof_eligibility() {
    let route = eth_to_sol();
    let record = burn_confirmed_record(route);
    let now = Timestamp::from_millis(TIME);

    // Both lookup kinds converge on the same InspectTransfer answer; missing
    // and ambiguous lookup refusals are named terminals with no guessed record.
    assert_eq!(
        InspectTransferTask::new()
            .run(InspectTransferInput::NotFound)
            .terminal_state(),
        inspect_transfer_flow::State::NotFound
    );
    assert_eq!(
        InspectTransferTask::new()
            .run(InspectTransferInput::AmbiguousSource)
            .terminal_state(),
        inspect_transfer_flow::State::AmbiguousSource
    );
    let partial = InspectTransferTask::new().run(InspectTransferInput::Inspect {
        record: &record,
        source: None,
        proof: None,
        destination: None,
        now,
    });
    assert_eq!(
        partial.terminal_state(),
        inspect_transfer_flow::State::Partial
    );
    let partial_answer = partial.answer().expect("partial answer");
    assert!(!partial_answer.complete);
    assert!(partial_answer.proof_request.is_some());

    // RefreshProof owns Ready/Pending/Expired/RateLimited/InvalidProof for the
    // same transfer and carries the shared status/receive projections.
    let refresh = RefreshProofTask::new();
    let ready_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::Ready,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let ready = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &ready_evidence,
    });
    assert_eq!(ready.terminal_state(), refresh_proof_flow::State::Ready);
    assert_eq!(
        ready.answer().report_status,
        BridgeTransferStatus::AttestationReady
    );
    assert_eq!(ready.answer().report_next_step, BridgeNextStep::Receive);
    assert!(ready.answer().report_error.is_none());
    assert!(ready.answer().receive_error.is_none());

    let pending_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::Pending,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let pending = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &pending_evidence,
    });
    assert_eq!(pending.terminal_state(), refresh_proof_flow::State::Pending);
    assert_eq!(
        pending.answer().report_status,
        BridgeTransferStatus::AttestationPending
    );
    assert_eq!(
        pending
            .answer()
            .receive_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::AttestationPending)
    );

    let expired_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::FastExpired,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let expired = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &expired_evidence,
    });
    assert_eq!(expired.terminal_state(), refresh_proof_flow::State::Expired);
    assert_eq!(
        expired.answer().report_next_step,
        BridgeNextStep::RequestReattestation
    );
    assert_eq!(
        expired
            .answer()
            .receive_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::AttestationExpired)
    );

    let rate_limited_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::RateLimited,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let rate_limited = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &rate_limited_evidence,
    });
    assert_eq!(
        rate_limited.terminal_state(),
        refresh_proof_flow::State::RateLimited
    );
    assert_eq!(
        rate_limited
            .answer()
            .report_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::AttestationRateLimited)
    );
    assert_eq!(
        rate_limited
            .answer()
            .receive_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::AttestationRateLimited)
    );

    let refused_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::Refused,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let invalid = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &refused_evidence,
    });
    assert_eq!(
        invalid.terminal_state(),
        refresh_proof_flow::State::InvalidProof
    );
    assert!(invalid.answer().conflicting);
    assert_eq!(
        invalid
            .answer()
            .receive_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::InvalidAttestation)
    );

    let unavailable_evidence = ObservedProofEvidence {
        state: ProofEvidenceState::Unavailable,
        attestation: None,
        rebound_message_id: None,
        observed_at: now,
    };
    let unavailable = refresh.run(RefreshProofInput {
        record: &record,
        evidence: &unavailable_evidence,
    });
    assert_eq!(
        unavailable.terminal_state(),
        refresh_proof_flow::State::InvalidProof
    );
    assert_eq!(
        unavailable
            .answer()
            .receive_error
            .as_ref()
            .map(BridgeError::code),
        Some(BridgeErrorCode::ManualIntervention)
    );

    // InspectTransfer consumes the same RefreshProof answer and reports the
    // ready progress plus the recommended receive next step.
    let inspected = InspectTransferTask::new().run(InspectTransferInput::Inspect {
        record: &record,
        source: None,
        proof: Some(&ready_evidence),
        destination: None,
        now,
    });
    assert_eq!(
        inspected.terminal_state(),
        inspect_transfer_flow::State::Progress
    );
    let answer = inspected.answer().expect("progress answer");
    assert!(answer.complete);
    assert_eq!(answer.report_status, BridgeTransferStatus::AttestationReady);
    assert_eq!(answer.next_step, BridgeNextStep::Receive);
    assert_eq!(
        answer.proof.as_ref().map(|proof| proof.proof_state),
        Some(ProofEvidenceState::Ready)
    );

    let manual = InspectTransferTask::new().run(InspectTransferInput::Inspect {
        record: &record,
        source: None,
        proof: Some(&refused_evidence),
        destination: None,
        now,
    });
    assert_eq!(
        manual.terminal_state(),
        inspect_transfer_flow::State::ManualIntervention
    );
}
