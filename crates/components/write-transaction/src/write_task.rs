//! Host-facing write transaction task machines and sessions.
//!
//! `ExecutionTask` remains the legacy public execution session until its own
//! slice. The disabled v1 TTY confirmation task was deleted; its independent
//! historical input machine/rule is crate-private test-only validation code
//! and is not an executable path. Both consume and produce only shared data
//! shapes; no plugin, host, I/O, clock or key material is named here.

use uniclaviger_data::shapes::Slot;
use uniclaviger_data::write::*;

use crate::execute::valid_self_transition;

pub use crate::execute::write_execution_flow;

#[cfg(test)]
pub(crate) mod historical {
    #![allow(dead_code)]
    use super::*;
    use crate::digest::compute_confirmation_digest;
    use crate::intent::historical_write_intent_flow;
    use crate::intent::{instruction_summary, preview_warnings, validate_intent, validate_quote};

    /// Events accepted by the confirmation session. Payloads carry only safe error
    /// codes or confirmation digests, never raw input.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum HistoricalConfirmationEvent {
        IntentValid,
        Rejected(WriteErrorCode),
        TargetReadFailed(WriteErrorCode),
        Confirmed(ConfirmationDigest),
        Declined,
        Expired,
        DigestMismatch,
        TargetMismatch,
        StateChanged,
        BoundsExceeded,
        PlanChangedWithinBounds,
        PlanChangedOutsideBounds,
    }

    fn confirmation_terminal(state: historical_write_intent_flow::State) -> bool {
        matches!(
            state,
            historical_write_intent_flow::State::Refused
                | historical_write_intent_flow::State::Failed
                | historical_write_intent_flow::State::Cancelled
                | historical_write_intent_flow::State::NeedsPreview
        )
    }

    /// Authorization/confirmation task session.
    #[derive(Debug, Clone)]
    pub(crate) struct HistoricalConfirmationInput {
        state: historical_write_intent_flow::State,
        intent: Option<WriteIntent>,
        confirmation_digest: Option<ConfirmationDigest>,
        contract_errors: Vec<WriteErrorCode>,
        last_error: Option<WriteErrorCode>,
    }

    impl HistoricalConfirmationInput {
        /// Start a fresh confirmation task at `Draft` for one frozen intent.
        pub fn new(intent: WriteIntent) -> Self {
            Self {
                state: historical_write_intent_flow::State::Draft,
                intent: Some(intent),
                confirmation_digest: None,
                contract_errors: Vec::new(),
                last_error: None,
            }
        }

        /// Alias for [`HistoricalConfirmationInput::new`].
        pub fn begin(intent: WriteIntent) -> Self {
            Self::new(intent)
        }

        pub fn state(&self) -> historical_write_intent_flow::State {
            self.state
        }

        pub fn intent(&self) -> Option<&WriteIntent> {
            self.intent.as_ref()
        }

        pub fn confirmation_digest(&self) -> Option<ConfirmationDigest> {
            self.confirmation_digest
        }

        pub fn contract_errors(&self) -> &[WriteErrorCode] {
            &self.contract_errors
        }

        pub fn last_error(&self) -> Option<WriteErrorCode> {
            self.last_error
        }

        fn record_contract_error(&mut self) {
            self.contract_errors.push(WriteErrorCode::ContractViolation);
            self.last_error = Some(WriteErrorCode::ContractViolation);
        }

        /// Validate the frozen intent, build the exact preview and bind its
        /// confirmation digest. Only valid from `Draft`; invalid intents or quotes
        /// refuse the task without echoing input.
        pub fn preview(
            &mut self,
            quote: CollateralQuote,
            rent: Vec<RentEstimate>,
            wallet_sol_balance: Option<u64>,
            signer_public_key: SignerPublicKey,
        ) -> Result<Preview, WriteErrorCode> {
            if self.state != historical_write_intent_flow::State::Draft {
                self.record_contract_error();
                return Err(WriteErrorCode::ContractViolation);
            }
            let Some(intent) = self.intent.clone() else {
                self.record_contract_error();
                return Err(WriteErrorCode::ContractViolation);
            };
            if let Err(code) = validate_intent(&intent) {
                self.advance(HistoricalConfirmationEvent::Rejected(code));
                return Err(code);
            }
            if let Err(code) = validate_quote(&intent, &quote) {
                self.advance(HistoricalConfirmationEvent::Rejected(code));
                return Err(code);
            }
            let digest = compute_confirmation_digest(&intent, &quote, &signer_public_key);
            let warnings = preview_warnings(&intent, &quote);
            let summary = instruction_summary(&intent);
            let preview = match Preview::new(
                intent,
                quote,
                rent,
                wallet_sol_balance,
                summary,
                warnings,
                digest,
                signer_public_key,
                None,
            ) {
                Ok(preview) => preview,
                Err(_) => {
                    self.advance(HistoricalConfirmationEvent::Rejected(
                        WriteErrorCode::ContractViolation,
                    ));
                    return Err(WriteErrorCode::ContractViolation);
                }
            };
            self.confirmation_digest = Some(digest);
            self.advance(HistoricalConfirmationEvent::IntentValid);
            Ok(preview)
        }

        /// Accept an explicit confirmation digest. A mismatch transitions to
        /// `NeedsPreview` and never reaches `Confirmed`.
        pub fn confirm(&mut self, digest: &ConfirmationDigest) -> Result<(), WriteErrorCode> {
            if self.state != historical_write_intent_flow::State::Previewed {
                self.record_contract_error();
                return Err(WriteErrorCode::ContractViolation);
            }
            self.advance(HistoricalConfirmationEvent::Confirmed(*digest));
            if self.state == historical_write_intent_flow::State::Confirmed {
                Ok(())
            } else {
                Err(self
                    .last_error
                    .unwrap_or(WriteErrorCode::ConfirmationDigestMismatch))
            }
        }

        pub fn decline(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::Declined)
        }

        pub fn expire(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::Expired)
        }

        pub fn target_mismatch(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::TargetMismatch)
        }

        pub fn state_changed(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::StateChanged)
        }

        pub fn bounds_exceeded(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::BoundsExceeded)
        }

        pub fn plan_changed_within_bounds(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::PlanChangedWithinBounds)
        }

        pub fn plan_changed_outside_bounds(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::PlanChangedOutsideBounds)
        }

        /// Advance one declared confirmation event. Non-stage events keep the
        /// current state and record a contract error.
        pub fn advance(&mut self, event: HistoricalConfirmationEvent) -> historical_write_intent_flow::State {
            if confirmation_terminal(self.state) {
                self.record_contract_error();
                return self.state;
            }
            let (machine_event, event_error) = match event {
                HistoricalConfirmationEvent::IntentValid => (historical_write_intent_flow::Event::IntentValid, None),
                HistoricalConfirmationEvent::Rejected(code) => (historical_write_intent_flow::Event::Rejected, Some(code)),
                HistoricalConfirmationEvent::TargetReadFailed(code) => {
                    (historical_write_intent_flow::Event::TargetReadFailed, Some(code))
                }
                HistoricalConfirmationEvent::Confirmed(digest) => {
                    if self.confirmation_digest == Some(digest) {
                        (historical_write_intent_flow::Event::Confirmed, None)
                    } else {
                        (
                            historical_write_intent_flow::Event::DigestMismatch,
                            Some(WriteErrorCode::ConfirmationDigestMismatch),
                        )
                    }
                }
                HistoricalConfirmationEvent::Declined => (historical_write_intent_flow::Event::Declined, None),
                HistoricalConfirmationEvent::Expired => (
                    historical_write_intent_flow::Event::Expired,
                    Some(WriteErrorCode::ConfirmationExpired),
                ),
                HistoricalConfirmationEvent::DigestMismatch => (
                    historical_write_intent_flow::Event::DigestMismatch,
                    Some(WriteErrorCode::ConfirmationDigestMismatch),
                ),
                HistoricalConfirmationEvent::TargetMismatch => (historical_write_intent_flow::Event::TargetMismatch, None),
                HistoricalConfirmationEvent::StateChanged => (historical_write_intent_flow::Event::StateChanged, None),
                HistoricalConfirmationEvent::BoundsExceeded => (
                    historical_write_intent_flow::Event::BoundsExceeded,
                    Some(WriteErrorCode::BoundsExceeded),
                ),
                HistoricalConfirmationEvent::PlanChangedWithinBounds => {
                    (historical_write_intent_flow::Event::PlanChangedWithinBounds, None)
                }
                HistoricalConfirmationEvent::PlanChangedOutsideBounds => (
                    historical_write_intent_flow::Event::PlanChangedOutsideBounds,
                    Some(WriteErrorCode::BoundsExceeded),
                ),
            };
            let Some(next) = self.state.step(machine_event) else {
                self.record_contract_error();
                return self.state;
            };
            let valid_self = self.state == historical_write_intent_flow::State::Confirmed
                && machine_event == historical_write_intent_flow::Event::PlanChangedWithinBounds;
            if next == self.state && !valid_self {
                self.contract_errors.push(WriteErrorCode::ContractViolation);
                self.last_error = Some(WriteErrorCode::ContractViolation);
                self.state = next;
                return self.state;
            }
            self.state = next;
            self.last_error = event_error;
            self.state
        }
    }

}

/// Events accepted by the execution session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionEvent {
    PlanCompiled,
    CompileFailed(WriteErrorCode),
    SimulationPassed,
    SimulationRejected(WriteErrorCode),
    SimulationChangedOutsideBounds,
    IdentityMismatch,
    SignatureReceived {
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
    },
    SignerRejected(WriteErrorCode),
    SignerUnavailable(WriteErrorCode),
    SubmitAccepted(SignatureBytes),
    SubmitRejected(WriteErrorCode),
    SubmitAmbiguous,
    ExpiredBeforeBroadcast,
    StatusConfirmed {
        slot: Slot,
    },
    StatusFailed(WriteErrorCode),
    StatusAbsent,
    PollTimeout,
    DuplicateAccepted,
    ResendSameBytes,
    ExpiredWithoutStatus,
}

/// Result of one execution event step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionOutcome {
    pub state: write_execution_flow::State,
    pub error: Option<WriteErrorCode>,
}

fn execution_terminal(state: write_execution_flow::State) -> bool {
    matches!(
        state,
        write_execution_flow::State::Confirmed
            | write_execution_flow::State::Failed
            | write_execution_flow::State::FailedBeforeSignature
            | write_execution_flow::State::FailedBeforeBroadcast
            | write_execution_flow::State::NotConfirmed
            | write_execution_flow::State::NeedsPreview
    )
}

/// Execution task session enforcing single-signature and no-re-sign rules.
#[derive(Debug, Clone)]
pub struct ExecutionTask {
    state: write_execution_flow::State,
    expected_signer: SignerPublicKey,
    signed_once: bool,
    signature: Option<SignatureBytes>,
    submitted_signature: Option<SignatureBytes>,
    slot: Option<Slot>,
    contract_errors: Vec<WriteErrorCode>,
    last_error: Option<WriteErrorCode>,
}

impl ExecutionTask {
    /// Start a fresh execution task at `Ready`, bound to the confirmed signer
    /// public key.
    pub fn new(expected_signer: SignerPublicKey) -> Self {
        Self {
            state: write_execution_flow::State::Ready,
            expected_signer,
            signed_once: false,
            signature: None,
            submitted_signature: None,
            slot: None,
            contract_errors: Vec::new(),
            last_error: None,
        }
    }

    pub fn state(&self) -> write_execution_flow::State {
        self.state
    }

    pub fn signature(&self) -> Option<SignatureBytes> {
        self.signature
    }

    pub fn submitted_signature(&self) -> Option<SignatureBytes> {
        self.submitted_signature
    }

    pub fn slot(&self) -> Option<Slot> {
        self.slot
    }

    pub fn contract_errors(&self) -> &[WriteErrorCode] {
        &self.contract_errors
    }

    pub fn last_error(&self) -> Option<WriteErrorCode> {
        self.last_error
    }

    fn contract_violation(&mut self) -> ExecutionOutcome {
        self.contract_errors.push(WriteErrorCode::ContractViolation);
        self.last_error = Some(WriteErrorCode::ContractViolation);
        ExecutionOutcome {
            state: self.state,
            error: Some(WriteErrorCode::ContractViolation),
        }
    }

    /// Advance one declared execution event. Events outside the current stage
    /// keep the state unchanged and record a contract error; a second
    /// signature event is always refused.
    pub fn advance(&mut self, event: ExecutionEvent) -> ExecutionOutcome {
        if execution_terminal(self.state) {
            return self.contract_violation();
        }
        let machine_event = match event {
            ExecutionEvent::PlanCompiled => write_execution_flow::Event::PlanCompiled,
            ExecutionEvent::CompileFailed(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::CompileFailed
            }
            ExecutionEvent::SimulationPassed => write_execution_flow::Event::SimulationPassed,
            ExecutionEvent::SimulationRejected(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::SimulationRejected
            }
            ExecutionEvent::SimulationChangedOutsideBounds => {
                self.last_error = Some(WriteErrorCode::BoundsExceeded);
                write_execution_flow::Event::SimulationChangedOutsideBounds
            }
            ExecutionEvent::IdentityMismatch => {
                self.last_error = Some(WriteErrorCode::SignerIdentityMismatch);
                write_execution_flow::Event::IdentityMismatch
            }
            ExecutionEvent::SignatureReceived {
                signature,
                signer_public_key,
            } => {
                if self.state != write_execution_flow::State::AwaitingSignature || self.signed_once
                {
                    return self.contract_violation();
                }
                if signer_public_key != self.expected_signer {
                    self.last_error = Some(WriteErrorCode::SignerIdentityMismatch);
                    write_execution_flow::Event::IdentityMismatch
                } else {
                    self.signed_once = true;
                    self.signature = Some(signature);
                    self.last_error = None;
                    write_execution_flow::Event::SignatureReceived
                }
            }
            ExecutionEvent::SignerRejected(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::SignerRejected
            }
            ExecutionEvent::SignerUnavailable(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::SignerUnavailable
            }
            ExecutionEvent::SubmitAccepted(signature) => {
                if self.signature != Some(signature) {
                    return self.contract_violation();
                }
                self.submitted_signature = Some(signature);
                self.last_error = None;
                write_execution_flow::Event::SubmitAccepted
            }
            ExecutionEvent::SubmitRejected(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::SubmitRejected
            }
            ExecutionEvent::SubmitAmbiguous => {
                self.last_error = Some(WriteErrorCode::SubmitUnknown);
                write_execution_flow::Event::SubmitAmbiguous
            }
            ExecutionEvent::ExpiredBeforeBroadcast => {
                self.last_error = Some(WriteErrorCode::ExpiredBeforeBroadcast);
                write_execution_flow::Event::ExpiredBeforeBroadcast
            }
            ExecutionEvent::StatusConfirmed { slot } => {
                self.slot = Some(slot);
                self.last_error = None;
                write_execution_flow::Event::StatusConfirmed
            }
            ExecutionEvent::StatusFailed(code) => {
                self.last_error = Some(code);
                write_execution_flow::Event::StatusFailed
            }
            ExecutionEvent::StatusAbsent => write_execution_flow::Event::StatusAbsent,
            ExecutionEvent::PollTimeout => {
                self.last_error = Some(WriteErrorCode::SubmitUnknown);
                write_execution_flow::Event::PollTimeout
            }
            ExecutionEvent::DuplicateAccepted => write_execution_flow::Event::DuplicateAccepted,
            ExecutionEvent::ResendSameBytes => write_execution_flow::Event::ResendSameBytes,
            ExecutionEvent::ExpiredWithoutStatus => {
                self.last_error = Some(WriteErrorCode::NotConfirmed);
                write_execution_flow::Event::ExpiredWithoutStatus
            }
        };
        let Some(next) = self.state.step(machine_event) else {
            return self.contract_violation();
        };
        if next == self.state && !valid_self_transition(self.state, machine_event) {
            let state = self.state;
            self.contract_errors.push(WriteErrorCode::ContractViolation);
            self.last_error = Some(WriteErrorCode::ContractViolation);
            return ExecutionOutcome {
                state,
                error: Some(WriteErrorCode::ContractViolation),
            };
        }
        self.state = next;
        ExecutionOutcome {
            state: self.state,
            error: self.last_error,
        }
    }
}
