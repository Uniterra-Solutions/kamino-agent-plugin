//! Historical write-intent confirmation and execution input sessions.
//!
//! The legacy public v1 confirmation and execution execution paths were
//! deleted. Only these crate-private, test-only historical input sessions and
//! their pure validation rules remain non-executable; they consume and
//! produce only shared data shapes, and no plugin, host, I/O, clock or key
//! material is named here.

#[cfg(test)]
pub(crate) mod historical {
    use crate::digest::compute_confirmation_digest;
    use crate::intent::historical_write_intent_flow;
    use crate::intent::{instruction_summary, preview_warnings, validate_intent, validate_quote};
    use uniclaviger_data::shapes::Slot;
    use uniclaviger_data::write::*;

    uniclaviger_kernel::machine! {
        /// Independent historical execution input machine: compile -> simulate -> sign -> submit -> confirm; non-executable validation only.
        pub(crate) historical_write_execution_flow {
            initial: Ready;
            states {
                Ready, Simulating, AwaitingSignature, Signed, Submitted,
                SubmittedUnknown
            }
            terminal {
                Confirmed, Failed, FailedBeforeSignature, FailedBeforeBroadcast,
                NotConfirmed, NeedsPreview
            }
            events {
                PlanCompiled, CompileFailed, SimulationPassed, SimulationRejected,
                SimulationChangedOutsideBounds, IdentityMismatch, SignatureReceived,
                SignerRejected, SignerUnavailable, SubmitAccepted, SubmitRejected,
                SubmitAmbiguous, ExpiredBeforeBroadcast, StatusConfirmed,
                StatusFailed, StatusAbsent, PollTimeout, DuplicateAccepted,
                ResendSameBytes, ExpiredWithoutStatus
            }
            open {}
            transitions {
                Ready {
                    PlanCompiled => Simulating,
                    CompileFailed => FailedBeforeSignature,
                    SimulationPassed => Ready,
                    SimulationRejected => Ready,
                    SimulationChangedOutsideBounds => Ready,
                    IdentityMismatch => Ready,
                    SignatureReceived => Ready,
                    SignerRejected => Ready,
                    SignerUnavailable => Ready,
                    SubmitAccepted => Ready,
                    SubmitRejected => Ready,
                    SubmitAmbiguous => Ready,
                    ExpiredBeforeBroadcast => Ready,
                    StatusConfirmed => Ready,
                    StatusFailed => Ready,
                    StatusAbsent => Ready,
                    PollTimeout => Ready,
                    DuplicateAccepted => Ready,
                    ResendSameBytes => Ready,
                    ExpiredWithoutStatus => Ready,
                }
                Simulating {
                    PlanCompiled => Simulating,
                    CompileFailed => Simulating,
                    SimulationPassed => AwaitingSignature,
                    SimulationRejected => FailedBeforeSignature,
                    SimulationChangedOutsideBounds => NeedsPreview,
                    IdentityMismatch => Simulating,
                    SignatureReceived => Simulating,
                    SignerRejected => Simulating,
                    SignerUnavailable => Simulating,
                    SubmitAccepted => Simulating,
                    SubmitRejected => Simulating,
                    SubmitAmbiguous => Simulating,
                    ExpiredBeforeBroadcast => Simulating,
                    StatusConfirmed => Simulating,
                    StatusFailed => Simulating,
                    StatusAbsent => Simulating,
                    PollTimeout => Simulating,
                    DuplicateAccepted => Simulating,
                    ResendSameBytes => Simulating,
                    ExpiredWithoutStatus => Simulating,
                }
                AwaitingSignature {
                    PlanCompiled => AwaitingSignature,
                    CompileFailed => AwaitingSignature,
                    SimulationPassed => AwaitingSignature,
                    SimulationRejected => AwaitingSignature,
                    SimulationChangedOutsideBounds => AwaitingSignature,
                    IdentityMismatch => FailedBeforeSignature,
                    SignatureReceived => Signed,
                    SignerRejected => FailedBeforeSignature,
                    SignerUnavailable => FailedBeforeSignature,
                    SubmitAccepted => AwaitingSignature,
                    SubmitRejected => AwaitingSignature,
                    SubmitAmbiguous => AwaitingSignature,
                    ExpiredBeforeBroadcast => AwaitingSignature,
                    StatusConfirmed => AwaitingSignature,
                    StatusFailed => AwaitingSignature,
                    StatusAbsent => AwaitingSignature,
                    PollTimeout => AwaitingSignature,
                    DuplicateAccepted => AwaitingSignature,
                    ResendSameBytes => AwaitingSignature,
                    ExpiredWithoutStatus => AwaitingSignature,
                }
                Signed {
                    PlanCompiled => Signed,
                    CompileFailed => Signed,
                    SimulationPassed => Signed,
                    SimulationRejected => Signed,
                    SimulationChangedOutsideBounds => Signed,
                    IdentityMismatch => Signed,
                    SignatureReceived => Signed,
                    SignerRejected => Signed,
                    SignerUnavailable => Signed,
                    SubmitAccepted => Submitted,
                    SubmitRejected => FailedBeforeBroadcast,
                    SubmitAmbiguous => SubmittedUnknown,
                    ExpiredBeforeBroadcast => NotConfirmed,
                    StatusConfirmed => Signed,
                    StatusFailed => Signed,
                    StatusAbsent => Signed,
                    PollTimeout => Signed,
                    DuplicateAccepted => Signed,
                    ResendSameBytes => Signed,
                    ExpiredWithoutStatus => Signed,
                }
                Submitted {
                    PlanCompiled => Submitted,
                    CompileFailed => Submitted,
                    SimulationPassed => Submitted,
                    SimulationRejected => Submitted,
                    SimulationChangedOutsideBounds => Submitted,
                    IdentityMismatch => Submitted,
                    SignatureReceived => Submitted,
                    SignerRejected => Submitted,
                    SignerUnavailable => Submitted,
                    SubmitAccepted => Submitted,
                    SubmitRejected => Submitted,
                    SubmitAmbiguous => Submitted,
                    ExpiredBeforeBroadcast => Submitted,
                    StatusConfirmed => Confirmed,
                    StatusFailed => Failed,
                    StatusAbsent => SubmittedUnknown,
                    PollTimeout => SubmittedUnknown,
                    DuplicateAccepted => Submitted,
                    ResendSameBytes => Submitted,
                    ExpiredWithoutStatus => Submitted,
                }
                SubmittedUnknown {
                    PlanCompiled => SubmittedUnknown,
                    CompileFailed => SubmittedUnknown,
                    SimulationPassed => SubmittedUnknown,
                    SimulationRejected => SubmittedUnknown,
                    SimulationChangedOutsideBounds => SubmittedUnknown,
                    IdentityMismatch => SubmittedUnknown,
                    SignatureReceived => SubmittedUnknown,
                    SignerRejected => SubmittedUnknown,
                    SignerUnavailable => SubmittedUnknown,
                    SubmitAccepted => SubmittedUnknown,
                    SubmitRejected => SubmittedUnknown,
                    SubmitAmbiguous => SubmittedUnknown,
                    ExpiredBeforeBroadcast => SubmittedUnknown,
                    StatusConfirmed => Confirmed,
                    StatusFailed => Failed,
                    StatusAbsent => SubmittedUnknown,
                    PollTimeout => SubmittedUnknown,
                    DuplicateAccepted => SubmittedUnknown,
                    ResendSameBytes => Submitted,
                    ExpiredWithoutStatus => NotConfirmed,
                }
            }
        }
    }

    /// True when an event holds the same state as a legitimate self-loop rather
    /// than an out-of-stage no-op. Used by the session to distinguish accepted
    /// duplicate-submission status refresh from contract violations.
    pub(crate) fn valid_self_transition(
        state: historical_write_execution_flow::State,
        event: historical_write_execution_flow::Event,
    ) -> bool {
        matches!(
            (state, event),
            (
                historical_write_execution_flow::State::Submitted,
                historical_write_execution_flow::Event::DuplicateAccepted
            ) | (
                historical_write_execution_flow::State::SubmittedUnknown,
                historical_write_execution_flow::Event::StatusAbsent
            )
        )
    }

    /// Events accepted by the confirmation session. Payloads carry only safe error
    /// codes or confirmation digests, never raw input.
    #[allow(dead_code)]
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

        pub fn state(&self) -> historical_write_intent_flow::State {
            self.state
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

        pub fn plan_changed_within_bounds(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::PlanChangedWithinBounds)
        }

        pub fn plan_changed_outside_bounds(&mut self) -> historical_write_intent_flow::State {
            self.advance(HistoricalConfirmationEvent::PlanChangedOutsideBounds)
        }

        /// Advance one declared confirmation event. Non-stage events keep the
        /// current state and record a contract error.
        pub fn advance(
            &mut self,
            event: HistoricalConfirmationEvent,
        ) -> historical_write_intent_flow::State {
            if confirmation_terminal(self.state) {
                self.record_contract_error();
                return self.state;
            }
            let (machine_event, event_error) = match event {
                HistoricalConfirmationEvent::IntentValid => {
                    (historical_write_intent_flow::Event::IntentValid, None)
                }
                HistoricalConfirmationEvent::Rejected(code) => {
                    (historical_write_intent_flow::Event::Rejected, Some(code))
                }
                HistoricalConfirmationEvent::TargetReadFailed(code) => (
                    historical_write_intent_flow::Event::TargetReadFailed,
                    Some(code),
                ),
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
                HistoricalConfirmationEvent::Declined => {
                    (historical_write_intent_flow::Event::Declined, None)
                }
                HistoricalConfirmationEvent::Expired => (
                    historical_write_intent_flow::Event::Expired,
                    Some(WriteErrorCode::ConfirmationExpired),
                ),
                HistoricalConfirmationEvent::DigestMismatch => (
                    historical_write_intent_flow::Event::DigestMismatch,
                    Some(WriteErrorCode::ConfirmationDigestMismatch),
                ),
                HistoricalConfirmationEvent::TargetMismatch => {
                    (historical_write_intent_flow::Event::TargetMismatch, None)
                }
                HistoricalConfirmationEvent::StateChanged => {
                    (historical_write_intent_flow::Event::StateChanged, None)
                }
                HistoricalConfirmationEvent::BoundsExceeded => (
                    historical_write_intent_flow::Event::BoundsExceeded,
                    Some(WriteErrorCode::BoundsExceeded),
                ),
                HistoricalConfirmationEvent::PlanChangedWithinBounds => (
                    historical_write_intent_flow::Event::PlanChangedWithinBounds,
                    None,
                ),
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

    /// Events accepted by the execution session.
    #[allow(dead_code)]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum HistoricalExecutionEvent {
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
    pub(crate) struct HistoricalExecutionOutcome {
        pub(crate) state: historical_write_execution_flow::State,
        pub(crate) error: Option<WriteErrorCode>,
    }

    fn execution_terminal(state: historical_write_execution_flow::State) -> bool {
        matches!(
            state,
            historical_write_execution_flow::State::Confirmed
                | historical_write_execution_flow::State::Failed
                | historical_write_execution_flow::State::FailedBeforeSignature
                | historical_write_execution_flow::State::FailedBeforeBroadcast
                | historical_write_execution_flow::State::NotConfirmed
                | historical_write_execution_flow::State::NeedsPreview
        )
    }

    /// Historical execution input session enforcing the original single-signature and no-re-sign assertions; non-executable and test-only.
    #[derive(Debug, Clone)]
    pub(crate) struct HistoricalExecutionInput {
        state: historical_write_execution_flow::State,
        expected_signer: SignerPublicKey,
        signed_once: bool,
        signature: Option<SignatureBytes>,
        submitted_signature: Option<SignatureBytes>,
        slot: Option<Slot>,
        contract_errors: Vec<WriteErrorCode>,
        last_error: Option<WriteErrorCode>,
    }

    impl HistoricalExecutionInput {
        /// Start a fresh execution task at `Ready`, bound to the confirmed signer
        /// public key.
        pub fn new(expected_signer: SignerPublicKey) -> Self {
            Self {
                state: historical_write_execution_flow::State::Ready,
                expected_signer,
                signed_once: false,
                signature: None,
                submitted_signature: None,
                slot: None,
                contract_errors: Vec::new(),
                last_error: None,
            }
        }

        pub fn signature(&self) -> Option<SignatureBytes> {
            self.signature
        }

        pub fn slot(&self) -> Option<Slot> {
            self.slot
        }

        pub fn contract_errors(&self) -> &[WriteErrorCode] {
            &self.contract_errors
        }

        fn contract_violation(&mut self) -> HistoricalExecutionOutcome {
            self.contract_errors.push(WriteErrorCode::ContractViolation);
            self.last_error = Some(WriteErrorCode::ContractViolation);
            HistoricalExecutionOutcome {
                state: self.state,
                error: Some(WriteErrorCode::ContractViolation),
            }
        }

        /// Advance one declared execution event. Events outside the current stage
        /// keep the state unchanged and record a contract error; a second
        /// signature event is always refused.
        pub fn advance(&mut self, event: HistoricalExecutionEvent) -> HistoricalExecutionOutcome {
            if execution_terminal(self.state) {
                return self.contract_violation();
            }
            let machine_event = match event {
                HistoricalExecutionEvent::PlanCompiled => {
                    historical_write_execution_flow::Event::PlanCompiled
                }
                HistoricalExecutionEvent::CompileFailed(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::CompileFailed
                }
                HistoricalExecutionEvent::SimulationPassed => {
                    historical_write_execution_flow::Event::SimulationPassed
                }
                HistoricalExecutionEvent::SimulationRejected(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::SimulationRejected
                }
                HistoricalExecutionEvent::SimulationChangedOutsideBounds => {
                    self.last_error = Some(WriteErrorCode::BoundsExceeded);
                    historical_write_execution_flow::Event::SimulationChangedOutsideBounds
                }
                HistoricalExecutionEvent::IdentityMismatch => {
                    self.last_error = Some(WriteErrorCode::SignerIdentityMismatch);
                    historical_write_execution_flow::Event::IdentityMismatch
                }
                HistoricalExecutionEvent::SignatureReceived {
                    signature,
                    signer_public_key,
                } => {
                    if self.state != historical_write_execution_flow::State::AwaitingSignature
                        || self.signed_once
                    {
                        return self.contract_violation();
                    }
                    if signer_public_key != self.expected_signer {
                        self.last_error = Some(WriteErrorCode::SignerIdentityMismatch);
                        historical_write_execution_flow::Event::IdentityMismatch
                    } else {
                        self.signed_once = true;
                        self.signature = Some(signature);
                        self.last_error = None;
                        historical_write_execution_flow::Event::SignatureReceived
                    }
                }
                HistoricalExecutionEvent::SignerRejected(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::SignerRejected
                }
                HistoricalExecutionEvent::SignerUnavailable(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::SignerUnavailable
                }
                HistoricalExecutionEvent::SubmitAccepted(signature) => {
                    if self.signature != Some(signature) {
                        return self.contract_violation();
                    }
                    self.submitted_signature = Some(signature);
                    self.last_error = None;
                    historical_write_execution_flow::Event::SubmitAccepted
                }
                HistoricalExecutionEvent::SubmitRejected(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::SubmitRejected
                }
                HistoricalExecutionEvent::SubmitAmbiguous => {
                    self.last_error = Some(WriteErrorCode::SubmitUnknown);
                    historical_write_execution_flow::Event::SubmitAmbiguous
                }
                HistoricalExecutionEvent::ExpiredBeforeBroadcast => {
                    self.last_error = Some(WriteErrorCode::ExpiredBeforeBroadcast);
                    historical_write_execution_flow::Event::ExpiredBeforeBroadcast
                }
                HistoricalExecutionEvent::StatusConfirmed { slot } => {
                    self.slot = Some(slot);
                    self.last_error = None;
                    historical_write_execution_flow::Event::StatusConfirmed
                }
                HistoricalExecutionEvent::StatusFailed(code) => {
                    self.last_error = Some(code);
                    historical_write_execution_flow::Event::StatusFailed
                }
                HistoricalExecutionEvent::StatusAbsent => {
                    historical_write_execution_flow::Event::StatusAbsent
                }
                HistoricalExecutionEvent::PollTimeout => {
                    self.last_error = Some(WriteErrorCode::SubmitUnknown);
                    historical_write_execution_flow::Event::PollTimeout
                }
                HistoricalExecutionEvent::DuplicateAccepted => {
                    historical_write_execution_flow::Event::DuplicateAccepted
                }
                HistoricalExecutionEvent::ResendSameBytes => {
                    historical_write_execution_flow::Event::ResendSameBytes
                }
                HistoricalExecutionEvent::ExpiredWithoutStatus => {
                    self.last_error = Some(WriteErrorCode::NotConfirmed);
                    historical_write_execution_flow::Event::ExpiredWithoutStatus
                }
            };
            let Some(next) = self.state.step(machine_event) else {
                return self.contract_violation();
            };
            if next == self.state && !valid_self_transition(self.state, machine_event) {
                let state = self.state;
                self.contract_errors.push(WriteErrorCode::ContractViolation);
                self.last_error = Some(WriteErrorCode::ContractViolation);
                return HistoricalExecutionOutcome {
                    state,
                    error: Some(WriteErrorCode::ContractViolation),
                };
            }
            self.state = next;
            HistoricalExecutionOutcome {
                state: self.state,
                error: self.last_error,
            }
        }
    }
}
