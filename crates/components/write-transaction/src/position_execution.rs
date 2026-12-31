//! v2 position execution decision machine.
//!
//! The machine encodes the execute-only effect chain:
//! `Execute -> LoadOriginal -> ValidateOriginal -> Replan -> Resimulate ->
//! ReadyToSign -> Claimed -> SignedVerified -> Frozen -> Submitted -> terminal`.
//!
//! Before a signature is accepted, a changed blockhash/height can only return
//! to `Replan`, which forces a fresh compile, fee/rent check and resimulation.
//! After `SignedVerified` there is no edge back to simulation, claiming or
//! signing; only the same frozen transaction may be broadcast or its status
//! checked. A simulate-only request never enters this machine.

uniclaviger_kernel::machine! {
    /// Execute-only confirmation, signing and submission decision flow.
    pub position_execution_flow {
        initial: Execute;
        states {
            Execute, LoadOriginal, ValidateOriginal, Replan, Resimulate, ReadyToSign, Claimed, SignedVerified, Frozen, Submitted
        }
        terminal {
            Confirmed, Failed, Rejected, Unknown, NeedsPreview, SimulationFailed, Refused
        }
        events {
            StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
        }
        open {}
        transitions {
            Execute {
                StartOriginalLoad => LoadOriginal,
            }
            LoadOriginal {
                OriginalLoaded => ValidateOriginal,
                OriginalRejected => NeedsPreview,
            }
            ValidateOriginal {
                OriginalValid => Replan,
                OriginalRejected => NeedsPreview,
            }
            Replan {
                Replanned => Resimulate,
                PlanRejected => Refused,
                LimitsRejected => NeedsPreview,
            }
            Resimulate {
                PlanRejected => Refused,
                Resimulated => ReadyToSign,
                SimulationRejected => SimulationFailed,
                LimitsRejected => NeedsPreview,
                BlockhashChangedBeforeSign => Replan,
            }
            ReadyToSign {
                LimitsRejected => NeedsPreview,
                BlockhashChangedBeforeSign => Replan,
                ClaimAcquired => Claimed,
                ClaimRejected => NeedsPreview,
                SignerRejected => Rejected,
            }
            Claimed {
                ClaimRejected => NeedsPreview,
                SignerRejected => Rejected,
                SignedVerified => SignedVerified,
            }
            SignedVerified {
                Frozen => Frozen,
                FreezeRejected => Unknown,
                ExpiredBeforeBroadcast => Unknown,
            }
            Frozen {
                ExpiredBeforeBroadcast => Unknown,
                BroadcastAccepted => Submitted,
                BroadcastRejected => Rejected,
                BroadcastAmbiguous => Submitted,
                BroadcastSignatureMismatch => Unknown,
            }
            Submitted {
                ResendSameBytes => Submitted,
                StatusConfirmed => Confirmed,
                StatusFailed => Failed,
                StatusAbsent => Submitted,
                StatusProcessed => Submitted,
                StatusUnresolved => Unknown,
                ExpiredAfterBroadcast => Unknown,
            }
        }
        reject {
            Execute {
                OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            LoadOriginal {
                StartOriginalLoad, OriginalValid, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            ValidateOriginal {
                StartOriginalLoad, OriginalLoaded, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            Replan {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Resimulated, SimulationRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            Resimulate {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            ReadyToSign {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            Claimed {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            SignedVerified {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            Frozen {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ResendSameBytes, StatusConfirmed, StatusFailed, StatusAbsent, StatusProcessed, StatusUnresolved, ExpiredAfterBroadcast
            }
            Submitted {
                StartOriginalLoad, OriginalLoaded, OriginalValid, OriginalRejected, Replanned, PlanRejected, Resimulated, SimulationRejected, LimitsRejected, BlockhashChangedBeforeSign, ClaimAcquired, ClaimRejected, SignerRejected, SignedVerified, SignRejected, Frozen, FreezeRejected, ExpiredBeforeBroadcast, BroadcastAccepted, BroadcastRejected, BroadcastAmbiguous, BroadcastSignatureMismatch
            }
        }
    }
}

/// True only for declared self-loops that represent legitimate post-signature
/// status refresh or same-bytes resend. Every other self-loop stays in state to
/// let the session record a contract violation explicitly.
pub(crate) fn valid_execution_self_transition(
    state: position_execution_flow::State,
    event: position_execution_flow::Event,
) -> bool {
    matches!(
        (state, event),
        (
            position_execution_flow::State::Submitted,
            position_execution_flow::Event::ResendSameBytes
        ) | (
            position_execution_flow::State::Submitted,
            position_execution_flow::Event::StatusAbsent
        ) | (
            position_execution_flow::State::Submitted,
            position_execution_flow::Event::StatusProcessed
        )
    )
}
