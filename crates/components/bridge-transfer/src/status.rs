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

/// Explicit candidate selection for one source transaction that yields more
/// than one transfer message. Multiple candidates never select a default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCandidateSelection {
    candidates: Vec<MessageId>,
}

impl BridgeCandidateSelection {
    pub fn new(candidates: Vec<MessageId>) -> Self {
        Self { candidates }
    }

    pub fn candidates(&self) -> &[MessageId] {
        &self.candidates
    }

    pub fn requires_selection(&self) -> bool {
        self.candidates.len() > 1
    }

    /// Select one candidate. Zero candidates and an unknown selection report
    /// `NoMatchingTransfer`; multiple candidates without an explicit selection
    /// report `MultipleCandidates` and never guess.
    pub fn select(&self, selected: Option<MessageId>) -> Result<MessageId, BridgeError> {
        match (self.candidates.len(), selected) {
            (0, _) => Err(bridge_error(
                BridgeErrorCode::NoMatchingTransfer,
                BridgeStage::Status,
                false,
                "provide a source transaction or transfer id that has a recorded message",
            )),
            (1, None) => Ok(self.candidates[0]),
            (_, Some(message_id)) => {
                if self.candidates.contains(&message_id) {
                    Ok(message_id)
                } else {
                    Err(bridge_error(
                        BridgeErrorCode::NoMatchingTransfer,
                        BridgeStage::Status,
                        false,
                        "select one message id from the recorded candidates",
                    ))
                }
            }
            (_, None) => Err(bridge_error(
                BridgeErrorCode::MultipleCandidates,
                BridgeStage::Status,
                false,
                "select one message id explicitly; multiple candidates are never guessed",
            )),
        }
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
