//! Component tests: exhaustive state tables, digest mutation, confirmation
//! binding, single-sign/no-re-sign invariants and obligation warnings.

use uniclaviger_data::shapes::{
    AccountId, ExactDecimal, MintId, Network, SafeErrorCode, Slot, WalletAddress,
};
use uniclaviger_data::write::*;
use uniclaviger_kernel::validate_machine;

use crate::intent::historical_write_intent_flow as write_intent_flow;
use crate::write_task::historical::historical_write_execution_flow as write_execution_flow;
use crate::write_task::historical::{
    HistoricalConfirmationEvent as ConfirmationEvent,
    HistoricalConfirmationInput as ConfirmationTask, HistoricalExecutionEvent as ExecutionEvent,
    HistoricalExecutionInput as ExecutionTask,
};

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifKr7Gtpidn136xtGXcq2schZx0wuxJp7pw";
const LIQUIDITY_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const PDA: &str = "11111111111111111111111111111111";

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn signer_a() -> SignerPublicKey {
    SignerPublicKey::from_bytes([7u8; 32])
}

fn signer_b() -> SignerPublicKey {
    SignerPublicKey::from_bytes([8u8; 32])
}

fn bounds() -> QuoteBounds {
    QuoteBounds::new(900, 1_000).unwrap()
}

fn intent_with_amount(
    operation: WriteOperation,
    resolution: ObligationResolution,
    amount: AmountSpec,
) -> WriteIntent {
    WriteIntent::new(
        operation,
        Network::MainnetBeta,
        wallet(),
        AccountId::new(MARKET),
        AccountId::new(OBLIGATION),
        resolution,
        AccountId::new(RESERVE),
        MintId(LIQUIDITY_MINT.to_string()),
        amount,
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        bounds(),
        PolicyVersion(1),
        "nonce-1".to_string(),
    )
    .unwrap()
}

fn existing_intent(amount: AmountSpec) -> WriteIntent {
    intent_with_amount(
        WriteOperation::DepositCollateral,
        ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
        amount,
    )
}

fn create_intent(amount: AmountSpec) -> WriteIntent {
    intent_with_amount(
        WriteOperation::DepositCollateral,
        ObligationResolution::create_new_vanilla(AccountId::new(PDA), true).unwrap(),
        amount,
    )
}

fn withdraw_intent(amount: AmountSpec, resolution: ObligationResolution) -> WriteIntent {
    intent_with_amount(WriteOperation::WithdrawCollateral, resolution, amount)
}

fn deposit_quote(amount: u64) -> CollateralQuote {
    CollateralQuote::deposit(amount, amount - 1, amount * 2, 6, 6, 900, 1_000).unwrap()
}

fn withdraw_quote(collateral: u64, closes_obligation: bool) -> CollateralQuote {
    CollateralQuote::withdraw(
        collateral,
        950,
        6,
        6,
        900,
        1_000,
        Some(ExactDecimal::parse("0.25").unwrap()),
        Some(ExactDecimal::parse("1.50").unwrap()),
        closes_obligation,
    )
    .unwrap()
}

fn rent() -> Vec<RentEstimate> {
    vec![
        RentEstimate::new(2_000_000, 3_344, Slot(100)).unwrap(),
        RentEstimate::new(1_000_000, 1_032, Slot(100)).unwrap(),
    ]
}

fn digests_differ(left: &ConfirmationDigest, right: &ConfirmationDigest) -> bool {
    left != right
}

#[test]
fn both_state_machines_validate_and_declare_every_cell() {
    for spec in [&write_intent_flow::SPEC, &write_execution_flow::SPEC] {
        assert_eq!(validate_machine(spec), Ok(()), "{} invalid", spec.name);
        assert!(
            spec.open.is_empty(),
            "{} must not use open states",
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
                "{} terminal state {} has outgoing edge",
                spec.name,
                transition.from
            );
        }
    }
}

#[test]
fn execution_machine_never_returns_to_simulating_or_awaiting_signature() {
    use crate::write_task::historical::historical_write_execution_flow::{Event, State};
    let post_sign = [
        State::Signed,
        State::Submitted,
        State::SubmittedUnknown,
        State::Confirmed,
        State::Failed,
        State::FailedBeforeBroadcast,
        State::NotConfirmed,
    ];
    for state in post_sign {
        for event in Event::ALL {
            if let Some(next) = state.step(*event) {
                assert!(
                    next != State::Simulating && next != State::AwaitingSignature,
                    "{state:?} + {event:?} returned to pre-signature state {next:?}"
                );
            }
        }
    }
}

#[test]
fn intent_validation_rejects_wrong_operation_amount_and_create_withdraw() {
    let deposit = existing_intent(AmountSpec::LiquidityBaseUnits(100));
    let mut task = ConfirmationTask::new(deposit);
    let preview = task
        .preview(deposit_quote(100), rent(), Some(5_000_000), signer_a())
        .unwrap();
    assert_eq!(preview.confirmation_digest().to_hex().len(), 64);
    assert_eq!(task.state(), write_intent_flow::State::Previewed);

    // Withdraw never creates an obligation.
    let bad = withdraw_intent(
        AmountSpec::CollateralBaseUnits(50),
        ObligationResolution::create_new_vanilla(AccountId::new(PDA), false).unwrap(),
    );
    let mut task = ConfirmationTask::new(bad);
    assert_eq!(
        task.preview(withdraw_quote(50, false), rent(), None, signer_a()),
        Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw)
    );
    assert_eq!(task.state(), write_intent_flow::State::Refused);

    // Deposit with a withdraw amount shape is refused.
    let bad = existing_intent(AmountSpec::CollateralBaseUnits(10));
    let mut task = ConfirmationTask::new(bad);
    assert_eq!(
        task.preview(deposit_quote(10), rent(), None, signer_a()),
        Err(WriteErrorCode::InvalidAmount)
    );
    assert_eq!(task.state(), write_intent_flow::State::Refused);

    // Non-mainnet intent cannot even be constructed.
    let error = WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::Devnet,
        wallet(),
        AccountId::new(MARKET),
        AccountId::new(OBLIGATION),
        ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
        AccountId::new(RESERVE),
        MintId(LIQUIDITY_MINT.to_string()),
        AmountSpec::LiquidityBaseUnits(1),
        FeeBound::new(1).unwrap(),
        RentBound::new(1).unwrap(),
        bounds(),
        PolicyVersion(1),
        "nonce".to_string(),
    )
    .unwrap_err();
    assert_eq!(error.code, SafeErrorCode::UnsupportedSource);
    // The fixed error never echoes the rejected wallet text.
    assert!(!error.message.contains(WALLET));
}

fn preview_digest(
    intent: WriteIntent,
    quote: CollateralQuote,
    signer: SignerPublicKey,
) -> ConfirmationDigest {
    let mut task = ConfirmationTask::new(intent);
    let preview = task
        .preview(quote, rent(), Some(10_000_000), signer)
        .unwrap();
    *preview.confirmation_digest()
}

#[test]
fn digest_binds_obligation_action_target_amount_bounds_signer_and_policy() {
    let base = preview_digest(
        existing_intent(AmountSpec::LiquidityBaseUnits(100)),
        deposit_quote(100),
        signer_a(),
    );
    let different_signer = preview_digest(
        existing_intent(AmountSpec::LiquidityBaseUnits(100)),
        deposit_quote(100),
        signer_b(),
    );
    assert!(digests_differ(&base, &different_signer));

    // Existing <-> create decision and PDA/tag/id/create_user_metadata all
    // change the digest.
    let created = preview_digest(
        create_intent(AmountSpec::LiquidityBaseUnits(100)),
        deposit_quote(100),
        signer_a(),
    );
    assert!(digests_differ(&base, &created));
    let created_without_metadata = preview_digest(
        intent_with_amount(
            WriteOperation::DepositCollateral,
            ObligationResolution::create_new_vanilla(AccountId::new(PDA), false).unwrap(),
            AmountSpec::LiquidityBaseUnits(100),
        ),
        deposit_quote(100),
        signer_a(),
    );
    assert!(digests_differ(&created, &created_without_metadata));

    let mutation_cases: Vec<WriteIntent> = vec![
        // Different market.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new("Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk"),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            bounds(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different obligation.
        intent_with_amount(
            WriteOperation::DepositCollateral,
            ObligationResolution::use_existing(AccountId::new(
                "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw",
            ))
            .unwrap(),
            AmountSpec::LiquidityBaseUnits(100),
        ),
        // Different reserve.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new("another-reserve"),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            bounds(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different liquidity mint.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId("So11111111111111111111111111111111111111112".to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            bounds(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different amount.
        existing_intent(AmountSpec::LiquidityBaseUnits(101)),
        // Different fee bound.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_001).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            bounds(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different rent bound.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_001).unwrap(),
            bounds(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different quote bounds.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(901, 1_000).unwrap(),
            PolicyVersion(1),
            "nonce-1".to_string(),
        )
        .unwrap(),
        // Different policy version.
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(OBLIGATION),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
            AccountId::new(RESERVE),
            MintId(LIQUIDITY_MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(100),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            bounds(),
            PolicyVersion(2),
            "nonce-1".to_string(),
        )
        .unwrap(),
    ];
    for (index, mutated) in mutation_cases.into_iter().enumerate() {
        let quote = match mutated.amount() {
            AmountSpec::LiquidityBaseUnits(amount) => deposit_quote(amount),
            _ => deposit_quote(100),
        };
        let mutated_digest = preview_digest(mutated, quote, signer_a());
        assert!(
            digests_differ(&base, &mutated_digest),
            "mutation case {index} did not change the confirmation digest"
        );
    }
}

#[test]
fn confirmation_rejects_old_digest_after_existing_to_create_change() {
    let existing = existing_intent(AmountSpec::LiquidityBaseUnits(100));
    let mut task = ConfirmationTask::new(existing);
    let preview = task
        .preview(deposit_quote(100), rent(), Some(50_000_000), signer_a())
        .unwrap();
    let old_digest = *preview.confirmation_digest();

    // A new task for a create decision must not accept the old digest.
    let created = create_intent(AmountSpec::LiquidityBaseUnits(100));
    let mut next = ConfirmationTask::new(created);
    let next_preview = next
        .preview(deposit_quote(100), rent(), Some(50_000_000), signer_a())
        .unwrap();
    assert!(digests_differ(
        &old_digest,
        next_preview.confirmation_digest()
    ));
    assert_eq!(
        next.confirm(&old_digest),
        Err(WriteErrorCode::ConfirmationDigestMismatch)
    );
    assert_eq!(next.state(), write_intent_flow::State::NeedsPreview);

    // The correct digest still confirms on a fresh task.
    let mut confirmed = ConfirmationTask::new(create_intent(AmountSpec::LiquidityBaseUnits(100)));
    let preview = confirmed
        .preview(deposit_quote(100), rent(), Some(50_000_000), signer_a())
        .unwrap();
    confirmed.confirm(preview.confirmation_digest()).unwrap();
    assert_eq!(confirmed.state(), write_intent_flow::State::Confirmed);
    assert_eq!(
        confirmed.plan_changed_within_bounds(),
        write_intent_flow::State::Confirmed
    );
    assert_eq!(
        confirmed.plan_changed_outside_bounds(),
        write_intent_flow::State::NeedsPreview
    );
    // Terminal state does not accept more confirmations.
    assert_eq!(
        confirmed.confirm(preview.confirmation_digest()),
        Err(WriteErrorCode::ContractViolation)
    );
}

#[test]
fn decline_expire_and_out_of_stage_events_never_confirm() {
    let intent = existing_intent(AmountSpec::LiquidityBaseUnits(100));
    let mut declined = ConfirmationTask::new(intent.clone());
    let preview = declined
        .preview(deposit_quote(100), rent(), None, signer_a())
        .unwrap();
    let digest = *preview.confirmation_digest();
    assert_eq!(declined.decline(), write_intent_flow::State::Cancelled);
    assert_eq!(
        declined.confirm(&digest),
        Err(WriteErrorCode::ContractViolation)
    );

    let mut expired = ConfirmationTask::new(intent);
    let _ = expired
        .preview(deposit_quote(100), rent(), None, signer_a())
        .unwrap();
    assert_eq!(expired.expire(), write_intent_flow::State::NeedsPreview);
    assert_eq!(
        expired.last_error(),
        Some(WriteErrorCode::ConfirmationExpired)
    );

    // Out-of-stage event keeps state and records a contract error.
    let mut task = ConfirmationTask::new(existing_intent(AmountSpec::LiquidityBaseUnits(100)));
    assert_eq!(
        task.advance(ConfirmationEvent::BoundsExceeded),
        write_intent_flow::State::Draft
    );
    assert_eq!(task.contract_errors(), &[WriteErrorCode::ContractViolation]);
}

#[test]
fn preview_warns_when_obligation_is_created_or_closed() {
    let mut creating = ConfirmationTask::new(create_intent(AmountSpec::LiquidityBaseUnits(100)));
    let preview = creating
        .preview(deposit_quote(100), rent(), Some(1), signer_a())
        .unwrap();
    assert!(
        preview
            .warnings()
            .iter()
            .any(|warning| warning == "ObligationWillBeCreated")
    );
    assert_eq!(preview.total_rent_lamports(), 3_000_000);
    assert!(
        preview
            .instruction_summary()
            .contains(&InstructionKind::InitUserMetadata)
    );
    assert!(
        preview
            .instruction_summary()
            .contains(&InstructionKind::InitObligation)
    );

    let existing = existing_intent(AmountSpec::LiquidityBaseUnits(100));
    let mut existing_task = ConfirmationTask::new(existing);
    let existing_preview = existing_task
        .preview(deposit_quote(100), rent(), Some(1), signer_a())
        .unwrap();
    assert!(
        !existing_preview
            .warnings()
            .iter()
            .any(|warning| warning == "ObligationWillBeCreated")
    );
    assert!(
        !existing_preview
            .instruction_summary()
            .contains(&InstructionKind::InitObligation)
    );

    let withdraw = withdraw_intent(
        AmountSpec::CollateralBaseUnits(50),
        ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap(),
    );
    let mut withdraw_task = ConfirmationTask::new(withdraw);
    let withdraw_preview = withdraw_task
        .preview(withdraw_quote(50, true), rent(), Some(1), signer_a())
        .unwrap();
    assert!(
        withdraw_preview
            .warnings()
            .iter()
            .any(|warning| warning == "ObligationWillClose")
    );
}

#[test]
fn execution_enforces_single_signature_and_never_resigns() {
    let signer = signer_a();
    let signature = SignatureBytes::from_bytes([9u8; 64]);
    let mut task = ExecutionTask::new(signer.clone());
    assert_eq!(
        task.advance(ExecutionEvent::PlanCompiled).state,
        write_execution_flow::State::Simulating
    );
    assert_eq!(
        task.advance(ExecutionEvent::SimulationPassed).state,
        write_execution_flow::State::AwaitingSignature
    );
    let outcome = task.advance(ExecutionEvent::SignatureReceived {
        signature,
        signer_public_key: signer.clone(),
    });
    assert_eq!(outcome.state, write_execution_flow::State::Signed);
    assert_eq!(task.signature(), Some(signature));

    // A second signature event is refused without changing state or signature.
    let other = SignatureBytes::from_bytes([10u8; 64]);
    let repeated = task.advance(ExecutionEvent::SignatureReceived {
        signature: other,
        signer_public_key: signer.clone(),
    });
    assert_eq!(repeated.state, write_execution_flow::State::Signed);
    assert_eq!(repeated.error, Some(WriteErrorCode::ContractViolation));
    assert_eq!(task.signature(), Some(signature));
    assert!(!task.contract_errors().is_empty());

    // Submitting a different signature than the frozen signed one is refused.
    let wrong_submit = task.advance(ExecutionEvent::SubmitAccepted(other));
    assert_eq!(wrong_submit.state, write_execution_flow::State::Signed);
    assert_eq!(wrong_submit.error, Some(WriteErrorCode::ContractViolation));

    // Ambiguous broadcast enters SubmittedUnknown without re-signing.
    assert_eq!(
        task.advance(ExecutionEvent::SubmitAmbiguous).state,
        write_execution_flow::State::SubmittedUnknown
    );
    let resigned = task.advance(ExecutionEvent::SignatureReceived {
        signature: other,
        signer_public_key: signer.clone(),
    });
    assert_eq!(
        resigned.state,
        write_execution_flow::State::SubmittedUnknown
    );
    assert_eq!(resigned.error, Some(WriteErrorCode::ContractViolation));
    assert_eq!(task.signature(), Some(signature));

    assert_eq!(
        task.advance(ExecutionEvent::StatusAbsent).state,
        write_execution_flow::State::SubmittedUnknown
    );
    assert_eq!(
        task.advance(ExecutionEvent::ResendSameBytes).state,
        write_execution_flow::State::Submitted
    );
    assert_eq!(
        task.advance(ExecutionEvent::DuplicateAccepted).state,
        write_execution_flow::State::Submitted
    );
    let confirmed = task.advance(ExecutionEvent::StatusConfirmed { slot: Slot(42) });
    assert_eq!(confirmed.state, write_execution_flow::State::Confirmed);
    assert_eq!(task.slot(), Some(Slot(42)));
    assert_eq!(
        task.advance(ExecutionEvent::SubmitRejected(
            WriteErrorCode::SubmitRejected
        ))
        .state,
        write_execution_flow::State::Confirmed
    );
}

#[test]
fn execution_rejects_identity_mismatch_and_handles_expiry_terminals() {
    let signer = signer_a();
    let signature = SignatureBytes::from_bytes([3u8; 64]);
    let mut task = ExecutionTask::new(signer.clone());
    task.advance(ExecutionEvent::PlanCompiled);
    task.advance(ExecutionEvent::SimulationPassed);
    let mismatch = task.advance(ExecutionEvent::SignatureReceived {
        signature,
        signer_public_key: signer_b(),
    });
    assert_eq!(
        mismatch.state,
        write_execution_flow::State::FailedBeforeSignature
    );
    assert_eq!(mismatch.error, Some(WriteErrorCode::SignerIdentityMismatch));
    assert_eq!(task.signature(), None);

    let mut task = ExecutionTask::new(signer.clone());
    task.advance(ExecutionEvent::PlanCompiled);
    task.advance(ExecutionEvent::SimulationPassed);
    task.advance(ExecutionEvent::SignatureReceived {
        signature,
        signer_public_key: signer,
    });
    assert_eq!(
        task.advance(ExecutionEvent::ExpiredBeforeBroadcast).state,
        write_execution_flow::State::NotConfirmed
    );

    let mut task = ExecutionTask::new(signer_a());
    task.advance(ExecutionEvent::PlanCompiled);
    assert_eq!(
        task.advance(ExecutionEvent::SimulationChangedOutsideBounds)
            .state,
        write_execution_flow::State::NeedsPreview
    );
}

fn bounded_sequences(
    initial: write_intent_flow::State,
    events: &[write_intent_flow::Event],
    depth: usize,
    state: write_intent_flow::State,
) -> usize {
    if depth == 0 {
        return 1;
    }
    let mut visited = 0;
    for event in events {
        let next = state.step(*event).unwrap_or(state);
        visited += bounded_sequences(initial, events, depth - 1, next);
    }
    let _ = initial;
    visited
}

#[test]
fn bounded_exhaustive_sequences_keep_declared_states_and_terminal_lock() {
    use crate::intent::historical_write_intent_flow::{Event, State};
    let sequences = bounded_sequences(State::Draft, Event::ALL, 3, State::Draft);
    assert_eq!(sequences, Event::ALL.len().pow(3));
    for terminal in [
        State::Refused,
        State::Failed,
        State::Cancelled,
        State::NeedsPreview,
    ] {
        for event in Event::ALL {
            assert_eq!(terminal.step(*event), None, "terminal {terminal:?} moved");
        }
    }

    use crate::write_task::historical::historical_write_execution_flow::{
        Event as ExecEvent, State as ExecState,
    };
    let mut total = 0;
    for event_a in ExecEvent::ALL {
        let first = ExecState::Ready.step(*event_a).unwrap();
        for event_b in ExecEvent::ALL {
            let second = first.step(*event_b).unwrap_or(first);
            for event_c in ExecEvent::ALL {
                let _third = second.step(*event_c).unwrap_or(second);
                total += 1;
            }
        }
    }
    assert_eq!(total, ExecEvent::ALL.len().pow(3));
    for terminal in [
        ExecState::Confirmed,
        ExecState::Failed,
        ExecState::FailedBeforeSignature,
        ExecState::FailedBeforeBroadcast,
        ExecState::NotConfirmed,
        ExecState::NeedsPreview,
    ] {
        for event in ExecEvent::ALL {
            assert_eq!(terminal.step(*event), None, "terminal {terminal:?} moved");
        }
    }
}
