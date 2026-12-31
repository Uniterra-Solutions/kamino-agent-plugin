//! Historical write execution input machine and pure policy helpers.
//!
//! This is a non-executable, crate-private test-only historical input table
//! kept for the original single-signature/no-re-sign and terminal-lock
//! validation assertions. The public legacy `ExecutionTask`/`write_execution_flow`
//! execution path was deleted; only the current v2 position task machines are
//! executable. The machine accepts discrete events only: time, retries,
//! polling and backoff stay in the Host outside this table. Non-stage events
//! keep the current state so the session records a contract error; after a
//! signature is received there is no cell that returns to simulating or
//! awaiting signature.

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
