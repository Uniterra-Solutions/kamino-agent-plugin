//! Bridge attestation status machine, candidate selection and resume planning.
//!
//! Status and resume consume only durable transfer facts and typed attestation
//! answers. They never request a signature, never broadcast, never produce a
//! new burn and never wait or retry inside the state machine. Multiple message
//! candidates require an explicit caller selection; no candidate is guessed.

use uniclaviger_data::bridge::*;

use crate::policy::{bridge_error, contract_violation};

uniclaviger_kernel::machine! {
    /// Attestation status flow: awaiting -> pending/expired/ready/rate-limited
    /// or explicit manual intervention. Reattestation only returns to awaiting
    /// the attestation answer and never authorizes a chain operation.
    pub bridge_attestation_flow {
        initial: Awaiting;
        states { Awaiting, Pending, Expired, Ready, RateLimited }
        terminal { ManualIntervention }
        events {
            PendingAnswer,
            ExpiredAnswer,
            ReadyAnswer,
            RateLimitedAnswer,
            UnavailableAnswer,
            ReattestRequested
        }
        open {}
        transitions {
            Awaiting {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Pending {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Expired {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Ready {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Ready,
            }
            RateLimited {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ResolveEvidence operation: associate one protocol-observed message
    /// with the durable transfer record's product facts, or resolve the
    /// record's expected transfer facts and effective message identity.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub resolve_evidence_flow {
        initial: Requested;
        states { Requested, Resolving, Finalizing }
        terminal { Matched, IdentityMismatch, InvalidAttestation }
        events {
            Begin, ResolvedMatch, ResolvedIdentityMismatch,
            ResolvedInvalidAttestation, Finalize, ReachMatched,
            ReachIdentityMismatch, ReachInvalidAttestation
        }
        open {}
        transitions {
            Requested { Begin => Resolving }
            Resolving {
                ResolvedMatch => Finalizing,
                ResolvedIdentityMismatch => Finalizing,
                ResolvedInvalidAttestation => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachMatched => Matched,
                ReachIdentityMismatch => IdentityMismatch,
                ReachInvalidAttestation => InvalidAttestation,
            }
        }
        reject {
            Requested {
                ResolvedMatch, ResolvedIdentityMismatch,
                ResolvedInvalidAttestation, Finalize, ReachMatched,
                ReachIdentityMismatch, ReachInvalidAttestation
            }
            Resolving {
                Begin, Finalize, ReachMatched, ReachIdentityMismatch,
                ReachInvalidAttestation
            }
            Finalizing {
                Begin, ResolvedMatch, ResolvedIdentityMismatch,
                ResolvedInvalidAttestation
            }
        }
    }
}

/// Protocol-observed message facts supplied by the Host after the cctp
/// BindMessage protocol operation. The component owns only the product
/// association with the durable transfer record and the recipient-word
/// relation, never protocol parsing or template comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedMessageEvidence<'a> {
    pub message_id: MessageId,
    pub source_domain: CctpDomain,
    pub destination_domain: CctpDomain,
    pub asset: NativeUsdcAsset,
    pub amount: UsdcAmount,
    pub payer: ChainAccountAddress,
    pub mint_recipient: [u8; 32],
    pub solana_recipient: Option<&'a SolanaUsdcRecipient>,
}

/// Optional declaration of the product facts, payer and message identity that
/// one observed message must match. Absent fields are not guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceExpectation<'a> {
    pub verified: Option<&'a VerifiedTransferFacts>,
    pub payer: Option<&'a ChainAccountAddress>,
    pub message_id: Option<MessageId>,
}

/// Product association resolved from one durable transfer record: the checked
/// expected transfer facts, payer and the original/attested/effective message
/// identities. The top-level recorded message identity is never rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRecordEvidence {
    pub verified: VerifiedTransferFacts,
    pub payer: ChainAccountAddress,
    pub recorded_message_id: Option<MessageId>,
    pub attested_message_id: Option<MessageId>,
    pub effective_message_id: Option<MessageId>,
}

/// Product association resolved from one observed protocol message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMessageEvidence {
    pub verified: VerifiedTransferFacts,
    pub payer: ChainAccountAddress,
    pub message_id: MessageId,
}

/// Declared input for the ResolveEvidence operation.
#[derive(Debug, Clone)]
pub enum ResolveEvidenceInput<'a> {
    Record {
        record: &'a BridgeTransferRecord,
        asset: NativeUsdcAsset,
    },
    Observe {
        observed: &'a ObservedMessageEvidence<'a>,
        expectation: Option<&'a EvidenceExpectation<'a>>,
    },
}

/// ResolveEvidence answer classes. `RecordMatched` and `MessageMatched` are
/// the two matched facts; mismatching product facts are `IdentityMismatch` and
/// malformed or unrepresentable facts are `InvalidAttestation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveEvidenceOutcome {
    RecordMatched(ResolvedRecordEvidence),
    MessageMatched(ResolvedMessageEvidence),
    IdentityMismatch,
    InvalidAttestation,
}

impl ResolveEvidenceOutcome {
    pub fn terminal_state(&self) -> resolve_evidence_flow::State {
        match self {
            Self::RecordMatched(_) | Self::MessageMatched(_) => {
                resolve_evidence_flow::State::Matched
            }
            Self::IdentityMismatch => resolve_evidence_flow::State::IdentityMismatch,
            Self::InvalidAttestation => resolve_evidence_flow::State::InvalidAttestation,
        }
    }
}

/// The single public ResolveEvidence operation handle. It also exposes the
/// single effective-message-identity lookup used by the component and Host.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResolveEvidenceTask;

impl ResolveEvidenceTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ResolveEvidenceInput<'_>) -> ResolveEvidenceOutcome {
        let mut state = resolve_evidence_flow::State::Requested
            .step(resolve_evidence_flow::Event::Begin)
            .expect("resolve_evidence_flow accepts Begin from Requested");
        let judged = match input {
            ResolveEvidenceInput::Record { record, asset } => judge_record_evidence(record, asset),
            ResolveEvidenceInput::Observe {
                observed,
                expectation,
            } => judge_observed_evidence(observed, expectation),
        };
        let (outcome, match_event, reach_event, expected_terminal) = match judged {
            Ok(JudgedEvidence::Record(resolved)) => (
                ResolveEvidenceOutcome::RecordMatched(resolved),
                resolve_evidence_flow::Event::ResolvedMatch,
                resolve_evidence_flow::Event::ReachMatched,
                resolve_evidence_flow::State::Matched,
            ),
            Ok(JudgedEvidence::Message(resolved)) => (
                ResolveEvidenceOutcome::MessageMatched(resolved),
                resolve_evidence_flow::Event::ResolvedMatch,
                resolve_evidence_flow::Event::ReachMatched,
                resolve_evidence_flow::State::Matched,
            ),
            Err(JudgedEvidenceError::IdentityMismatch) => (
                ResolveEvidenceOutcome::IdentityMismatch,
                resolve_evidence_flow::Event::ResolvedIdentityMismatch,
                resolve_evidence_flow::Event::ReachIdentityMismatch,
                resolve_evidence_flow::State::IdentityMismatch,
            ),
            Err(JudgedEvidenceError::InvalidAttestation) => (
                ResolveEvidenceOutcome::InvalidAttestation,
                resolve_evidence_flow::Event::ResolvedInvalidAttestation,
                resolve_evidence_flow::Event::ReachInvalidAttestation,
                resolve_evidence_flow::State::InvalidAttestation,
            ),
        };
        state = state
            .step(match_event)
            .expect("resolve_evidence_flow declares the matched refusal cell");
        state = state
            .step(resolve_evidence_flow::Event::Finalize)
            .expect("resolve_evidence_flow accepts Finalize from Finalizing");
        let terminal = state
            .step(reach_event)
            .expect("resolve_evidence_flow reaches its terminal state");
        debug_assert_eq!(terminal, expected_terminal);
        outcome
    }
}

pub(crate) fn effective_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok())
        .or_else(|| record.message_id())
}

fn attested_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok())
}

enum JudgedEvidence {
    Record(ResolvedRecordEvidence),
    Message(ResolvedMessageEvidence),
}

enum JudgedEvidenceError {
    IdentityMismatch,
    InvalidAttestation,
}

fn judge_record_evidence(
    record: &BridgeTransferRecord,
    asset: NativeUsdcAsset,
) -> Result<JudgedEvidence, JudgedEvidenceError> {
    let verified = VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        asset,
        record.amount(),
        record.recipient().clone(),
    )
    .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
    let recorded_message_id = record.message_id();
    let attested = attested_message_id(record);
    let effective_message_id = attested.or(recorded_message_id);
    Ok(JudgedEvidence::Record(ResolvedRecordEvidence {
        verified,
        payer: record.payer().clone(),
        recorded_message_id,
        attested_message_id: attested,
        effective_message_id,
    }))
}

fn judge_observed_evidence(
    observed: &ObservedMessageEvidence<'_>,
    expectation: Option<&EvidenceExpectation<'_>>,
) -> Result<JudgedEvidence, JudgedEvidenceError> {
    let destination = observed.destination_domain.chain();
    let recipient = match destination {
        BridgeChain::SolanaMainnetBeta => {
            let Some(solana) = observed.solana_recipient else {
                return Err(JudgedEvidenceError::InvalidAttestation);
            };
            if solana.ata().bytes() != observed.mint_recipient {
                return Err(JudgedEvidenceError::IdentityMismatch);
            }
            BridgeRecipient::solana(solana.clone())
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?
        }
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            if observed.mint_recipient[..12].iter().any(|byte| *byte != 0) {
                return Err(JudgedEvidenceError::InvalidAttestation);
            }
            let mut address = [0u8; 20];
            address.copy_from_slice(&observed.mint_recipient[12..32]);
            let address = EvmAddress::from_bytes(address)
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
            BridgeRecipient::evm(destination, address)
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?
        }
    };
    let verified = VerifiedTransferFacts::new(
        observed.source_domain,
        observed.destination_domain,
        observed.asset.clone(),
        observed.amount,
        recipient,
    )
    .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
    if let Some(expectation) = expectation {
        if expectation
            .verified
            .is_some_and(|expected| expected != &verified)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
        if expectation
            .payer
            .is_some_and(|expected| expected != &observed.payer)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
        if expectation
            .message_id
            .is_some_and(|expected| expected != observed.message_id)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
    }
    Ok(JudgedEvidence::Message(ResolvedMessageEvidence {
        verified,
        payer: observed.payer.clone(),
        message_id: observed.message_id,
    }))
}

fn legitimate_self(
    state: bridge_attestation_flow::State,
    event: bridge_attestation_flow::Event,
) -> bool {
    matches!(
        (state, event),
        (
            bridge_attestation_flow::State::Pending,
            bridge_attestation_flow::Event::PendingAnswer
        ) | (
            bridge_attestation_flow::State::Expired,
            bridge_attestation_flow::Event::ExpiredAnswer
        ) | (
            bridge_attestation_flow::State::Ready,
            bridge_attestation_flow::Event::ReadyAnswer
        ) | (
            bridge_attestation_flow::State::RateLimited,
            bridge_attestation_flow::Event::RateLimitedAnswer
        )
    )
}

/// Attestation status session. Every non-ready answer carries its explicit
/// reason in the frozen `IrisAttestation`; unavailable facts lead to terminal
/// manual intervention and never guess ready or completed.
#[derive(Debug, Clone)]
pub struct BridgeAttestationSession {
    state: bridge_attestation_flow::State,
    last_error: Option<BridgeError>,
    contract_errors: Vec<BridgeError>,
}

impl Default for BridgeAttestationSession {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeAttestationSession {
    pub fn new() -> Self {
        Self {
            state: bridge_attestation_flow::State::Awaiting,
            last_error: None,
            contract_errors: Vec::new(),
        }
    }

    pub fn state(&self) -> bridge_attestation_flow::State {
        self.state
    }

    pub fn last_error(&self) -> Option<&BridgeError> {
        self.last_error.as_ref()
    }

    pub fn contract_errors(&self) -> &[BridgeError] {
        &self.contract_errors
    }

    fn record_contract_error(&mut self) -> Result<bridge_attestation_flow::State, BridgeError> {
        let error = contract_violation();
        self.contract_errors.push(error.clone());
        self.last_error = Some(error.clone());
        Err(error)
    }

    /// Advance with one typed attestation answer. A status refresh self-loop
    /// for the same non-ready status is accepted; any other undeclared
    /// transition records a contract violation and never changes state.
    pub fn advance(
        &mut self,
        attestation: &IrisAttestation,
    ) -> Result<bridge_attestation_flow::State, BridgeError> {
        let event = match attestation.status() {
            IrisAttestationStatus::Pending => bridge_attestation_flow::Event::PendingAnswer,
            IrisAttestationStatus::Ready => bridge_attestation_flow::Event::ReadyAnswer,
            IrisAttestationStatus::Expired | IrisAttestationStatus::FastExpired => {
                bridge_attestation_flow::Event::ExpiredAnswer
            }
            IrisAttestationStatus::RateLimited => bridge_attestation_flow::Event::RateLimitedAnswer,
            IrisAttestationStatus::Unavailable => bridge_attestation_flow::Event::UnavailableAnswer,
        };
        self.advance_event(event, None)
    }

    fn advance_event(
        &mut self,
        event: bridge_attestation_flow::Event,
        error: Option<BridgeError>,
    ) -> Result<bridge_attestation_flow::State, BridgeError> {
        if matches!(
            self.state,
            bridge_attestation_flow::State::ManualIntervention
        ) {
            return self.record_contract_error();
        }
        let Some(next) = self.state.step(event) else {
            return self.record_contract_error();
        };
        if next == self.state && !legitimate_self(self.state, event) {
            return self.record_contract_error();
        }
        self.state = next;
        self.last_error = error;
        Ok(self.state)
    }

    /// Explicitly request a fresh attestation from the public attestation
    /// service. This is allowed only after an expired attestation and returns
    /// to awaiting the answer; it never produces any chain operation.
    pub fn request_reattest(&mut self) -> Result<bridge_attestation_flow::State, BridgeError> {
        if matches!(
            self.state,
            bridge_attestation_flow::State::ManualIntervention
        ) {
            return self.record_contract_error();
        }
        if self.state != bridge_attestation_flow::State::Expired {
            let error = if matches!(
                self.state,
                bridge_attestation_flow::State::Pending
                    | bridge_attestation_flow::State::RateLimited
            ) {
                bridge_error(
                    BridgeErrorCode::AttestationPending,
                    BridgeStage::Attest,
                    true,
                    "wait for the attestation answer before requesting a fresh attestation",
                )
            } else {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Attest,
                    false,
                    "request reattestation only after the attestation has expired",
                )
            };
            self.last_error = Some(error.clone());
            return Err(error);
        }
        self.advance_event(bridge_attestation_flow::Event::ReattestRequested, None)
    }

    /// Next step implied by the attestation state. Reattestation and waiting
    /// never request a burn or a receive.
    pub fn next_step(&self) -> BridgeNextStep {
        match self.state {
            bridge_attestation_flow::State::Expired => BridgeNextStep::RequestReattestation,
            bridge_attestation_flow::State::Ready => BridgeNextStep::Receive,
            bridge_attestation_flow::State::ManualIntervention => {
                BridgeNextStep::ManualIntervention
            }
            bridge_attestation_flow::State::Awaiting
            | bridge_attestation_flow::State::Pending
            | bridge_attestation_flow::State::RateLimited => BridgeNextStep::WaitForAttestation,
        }
    }
}

uniclaviger_kernel::machine! {
    /// SelectMessage operation: Requested + Start runs the private candidate
    /// selection judgement over zero/one/multiple recorded message candidates
    /// and an explicit --message-id choice. Multiple candidates never select a
    /// default. Every other cell is an explicit reject returning `None` with
    /// no self-loop.
    pub select_message_flow {
        initial: Requested;
        states { Requested, Selecting }
        terminal { Selected, NoCandidate, SelectionRequired, WrongMessage }
        events { Start, Selected, NoCandidate, SelectionRequired, WrongMessage }
        open {}
        transitions {
            Requested { Start => Selecting }
            Selecting {
                Selected => Selected,
                NoCandidate => NoCandidate,
                SelectionRequired => SelectionRequired,
                WrongMessage => WrongMessage,
            }
        }
        reject {
            Requested { Selected, NoCandidate, SelectionRequired, WrongMessage }
            Selecting { Start }
        }
    }
}

/// Declared input for one SelectMessage call. `candidates` are the message
/// identities offered by one source observation or record; `selected` is the
/// caller's explicit `--message-id` choice when present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectMessageInput {
    pub candidates: Vec<MessageId>,
    pub selected: Option<MessageId>,
}

/// Typed answer of the single SelectMessage operation: one selected message,
/// no candidate at all, multiple candidates requiring explicit selection, or
/// an explicit selection that is not one of the offered candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectMessageOutcome {
    Selected(MessageId),
    NoCandidate,
    SelectionRequired,
    WrongMessage,
}

impl SelectMessageOutcome {
    pub fn terminal_state(&self) -> select_message_flow::State {
        match self {
            Self::Selected(_) => select_message_flow::State::Selected,
            Self::NoCandidate => select_message_flow::State::NoCandidate,
            Self::SelectionRequired => select_message_flow::State::SelectionRequired,
            Self::WrongMessage => select_message_flow::State::WrongMessage,
        }
    }
}

/// The single public SelectMessage operation handle. Zero/one/multiple
/// candidates and the explicit selection membership rule live only here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SelectMessageTask;

impl SelectMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: SelectMessageInput) -> SelectMessageOutcome {
        let state = select_message_flow::State::Requested
            .step(select_message_flow::Event::Start)
            .expect("select_message_flow accepts Start from Requested");
        let outcome = judge_select_message(input);
        let event = match outcome.terminal_state() {
            select_message_flow::State::Selected => select_message_flow::Event::Selected,
            select_message_flow::State::NoCandidate => select_message_flow::Event::NoCandidate,
            select_message_flow::State::SelectionRequired => {
                select_message_flow::Event::SelectionRequired
            }
            select_message_flow::State::WrongMessage => select_message_flow::Event::WrongMessage,
            other => panic!("unexpected SelectMessage terminal {other:?}"),
        };
        let terminal = state
            .step(event)
            .expect("select_message_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn judge_select_message(input: SelectMessageInput) -> SelectMessageOutcome {
    match (input.candidates.len(), input.selected) {
        (0, _) => SelectMessageOutcome::NoCandidate,
        (1, None) => SelectMessageOutcome::Selected(input.candidates[0]),
        (_, Some(selected)) => {
            if input.candidates.contains(&selected) {
                SelectMessageOutcome::Selected(selected)
            } else {
                SelectMessageOutcome::WrongMessage
            }
        }
        (_, None) => SelectMessageOutcome::SelectionRequired,
    }
}

/// Resume action derived only from durable completed steps and recorded facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeResumeAction {
    PrecheckQuote,
    SimulateApprove,
    SimulateBurn,
    SimulateReceive,
    WaitForAttestation,
    RequestReattestationOnly,
    CheckStatus,
    Complete,
    ManualIntervention,
    Failed,
}

/// Resume plan for one durable transfer record. Completed steps are restored as
/// already done; resume never re-runs an approval, never produces a new burn
/// for a confirmed or unknown burn and never submits or signs anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeResumePlan {
    transfer_id: BridgeTransferId,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    restored_steps: Vec<BridgeWriteStep>,
    action: BridgeResumeAction,
}

impl BridgeResumePlan {
    pub fn from_record(record: &BridgeTransferRecord) -> Result<Self, BridgeError> {
        let mut restored_steps = Vec::new();
        for (step, step_record) in [
            (BridgeWriteStep::Approve, record.approve()),
            (BridgeWriteStep::Burn, record.burn()),
            (BridgeWriteStep::Receive, record.receive()),
        ] {
            if matches!(
                step_record.state(),
                BridgeStepState::Confirmed | BridgeStepState::Skipped
            ) {
                restored_steps.push(step);
            }
        }
        let status = record.status();
        let has_message_facts = record.message_id().is_some() && record.verified().is_some();
        let (action, next_step) = match status {
            BridgeTransferStatus::Precheck | BridgeTransferStatus::Quoted => {
                (BridgeResumeAction::PrecheckQuote, BridgeNextStep::Precheck)
            }
            BridgeTransferStatus::ApproveNeeded | BridgeTransferStatus::ApproveSimulated => {
                (BridgeResumeAction::SimulateApprove, BridgeNextStep::Approve)
            }
            BridgeTransferStatus::ApproveSkipped | BridgeTransferStatus::ApproveConfirmed => {
                (BridgeResumeAction::SimulateBurn, BridgeNextStep::Burn)
            }
            BridgeTransferStatus::BurnSimulated | BridgeTransferStatus::BurnFailed => {
                // The burn was never confirmed; only an explicit new
                // simulation and confirmation may follow a definite failure.
                (BridgeResumeAction::SimulateBurn, BridgeNextStep::Burn)
            }
            BridgeTransferStatus::BurnConfirmed => {
                if has_message_facts {
                    (
                        BridgeResumeAction::WaitForAttestation,
                        BridgeNextStep::WaitForAttestation,
                    )
                } else {
                    (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
                }
            }
            BridgeTransferStatus::BurnUnknown | BridgeTransferStatus::SubmitUnknown => {
                // Unknown broadcast retains the local signature and must be
                // queried; automatic re-burn is forbidden.
                (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
            }
            BridgeTransferStatus::AttestationPending => (
                BridgeResumeAction::WaitForAttestation,
                BridgeNextStep::WaitForAttestation,
            ),
            BridgeTransferStatus::AttestationExpired => (
                BridgeResumeAction::RequestReattestationOnly,
                BridgeNextStep::RequestReattestation,
            ),
            BridgeTransferStatus::AttestationReady => {
                (BridgeResumeAction::SimulateReceive, BridgeNextStep::Receive)
            }
            BridgeTransferStatus::ReceiveSimulated | BridgeTransferStatus::ReceiveFailed => {
                (BridgeResumeAction::SimulateReceive, BridgeNextStep::Receive)
            }
            BridgeTransferStatus::ReceiveUnknown => {
                (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
            }
            BridgeTransferStatus::ReceiveConfirmed | BridgeTransferStatus::Completed => {
                (BridgeResumeAction::Complete, BridgeNextStep::Complete)
            }
            BridgeTransferStatus::ManualIntervention => (
                BridgeResumeAction::ManualIntervention,
                BridgeNextStep::ManualIntervention,
            ),
            BridgeTransferStatus::Failed | BridgeTransferStatus::Rejected => {
                (BridgeResumeAction::Failed, BridgeNextStep::FixInput)
            }
        };
        // A confirmed or unknown burn is never turned into a new burn action,
        // regardless of status/step disagreement in stored facts.
        let burn_touched = matches!(
            record.burn().state(),
            BridgeStepState::Confirmed | BridgeStepState::SubmitUnknown
        );
        if burn_touched && action == BridgeResumeAction::SimulateBurn {
            return Err(bridge_error(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Resume,
                false,
                "query the existing burn status; never automatically re-burn",
            ));
        }
        Ok(Self {
            transfer_id: record.transfer_id().clone(),
            status,
            next_step,
            restored_steps,
            action,
        })
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn status(&self) -> BridgeTransferStatus {
        self.status
    }

    pub fn next_step(&self) -> BridgeNextStep {
        self.next_step
    }

    pub fn restored_steps(&self) -> &[BridgeWriteStep] {
        &self.restored_steps
    }

    pub fn action(&self) -> BridgeResumeAction {
        self.action
    }

    pub fn restores(&self, step: BridgeWriteStep) -> bool {
        self.restored_steps.contains(&step)
    }
}
