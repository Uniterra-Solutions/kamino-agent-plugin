//! Host-facing bridge write-step task machines and sessions.
//!
//! `BridgeTransferTask` consumes only frozen bridge shapes and typed plugin
//! answers. It never performs I/O, reads a clock, names a chain adapter or
//! plugin, sleeps, retries, waits for attestation inside a state machine,
//! signs, or broadcasts. Simulation and execution are separated into two
//! machines: a simulated step has no path to a signer or broadcaster, and an
//! executed step begins only from an explicitly loaded, unexpired, single-use
//! preview bound to the exact step digest. After a signature is verified there
//! is no edge back to simulation, claiming or signing.

use std::collections::BTreeSet;

use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{RequestId, Revision, Timestamp};
use uniclaviger_data::signer::{SignatureScheme, SignerKeySlot};

use crate::digest::{
    BridgeStepBinding, BridgeStepPreview, StepDigestInput, StepDigestOutcome, StepDigestTask,
    slot_and_scheme, step_chain,
};
use crate::policy::{
    BridgeExecutionAuthority, BridgeRequestMode, bridge_error, contract_violation,
};
use crate::status::{
    SelectMessageInput, SelectMessageOutcome, SelectMessageTask, effective_message_id,
};

uniclaviger_kernel::machine! {
    /// Simulate-only bridge step flow. It declares no signer, claim, freeze,
    /// broadcast or status events: a simulated answer can only reach terminal
    /// `Simulated`, `SimulationFailed` or `Refused`.
    pub bridge_step_simulation_flow {
        initial: Requested;
        states { Requested, Simulating }
        terminal { Simulated, SimulationFailed, Refused }
        events {
            BeginSimulation,
            SimulationPassed,
            SimulationReverted,
            PrerequisiteMissing
        }
        open {}
        transitions {
            Requested {
                BeginSimulation => Simulating,
                SimulationPassed => Requested,
                SimulationReverted => Requested,
                PrerequisiteMissing => Refused,
            }
            Simulating {
                BeginSimulation => Simulating,
                SimulationPassed => Simulated,
                SimulationReverted => SimulationFailed,
                PrerequisiteMissing => Refused,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Execute-only bridge write-step decision flow: load -> validate ->
    /// resimulate -> identity check -> single claim -> sign -> freeze ->
    /// broadcast -> confirm. A simulated step never enters this flow, and
    /// after a signature is verified there is no edge back to simulation,
    /// claiming or signing.
    pub bridge_step_execution_flow {
        initial: Execute;
        states {
            Execute, LoadPreview, ValidatePreview, Resimulate, ReadyToSign, IdentityChecked,
            Claimed, SignedVerified, Frozen, Submitted
        }
        terminal {
            Confirmed, Failed, Rejected, Unknown, NeedsPreview, SimulationFailed, Refused,
        }
        events {
            StartPreviewLoad, PreviewLoaded, PreviewValid, PreviewRejected,
            PreviewExpired, ClockRegressed, PrerequisiteMissing, ResimulationPassed,
            ResimulationFailed, IdentityVerified, IdentityMismatch, ClaimAcquired,
            ClaimRejected, SignerRejected, SignedVerified, SignatureInvalid,
            Frozen, FreezeFailed, BroadcastAccepted, BroadcastRejected,
            BroadcastAmbiguous, StatusConfirmed, StatusFailed, StatusPending,
            StatusUnknown,
        }
        open {}
        transitions {
            Execute {
                StartPreviewLoad => LoadPreview,
                PreviewLoaded => Execute,
                PreviewValid => Execute,
                PreviewRejected => Execute,
                PreviewExpired => Execute,
                ClockRegressed => Execute,
                PrerequisiteMissing => Refused,
                ResimulationPassed => Execute,
                ResimulationFailed => Execute,
                IdentityVerified => Execute,
                IdentityMismatch => Execute,
                ClaimAcquired => Execute,
                ClaimRejected => Execute,
                SignerRejected => Execute,
                SignedVerified => Execute,
                SignatureInvalid => Execute,
                Frozen => Execute,
                FreezeFailed => Execute,
                BroadcastAccepted => Execute,
                BroadcastRejected => Execute,
                BroadcastAmbiguous => Execute,
                StatusConfirmed => Execute,
                StatusFailed => Execute,
                StatusPending => Execute,
                StatusUnknown => Execute,
            }
            LoadPreview {
                StartPreviewLoad => LoadPreview,
                PreviewLoaded => ValidatePreview,
                PreviewValid => LoadPreview,
                PreviewRejected => NeedsPreview,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => NeedsPreview,
                ResimulationPassed => LoadPreview,
                ResimulationFailed => LoadPreview,
                IdentityVerified => LoadPreview,
                IdentityMismatch => LoadPreview,
                ClaimAcquired => LoadPreview,
                ClaimRejected => LoadPreview,
                SignerRejected => LoadPreview,
                SignedVerified => LoadPreview,
                SignatureInvalid => LoadPreview,
                Frozen => LoadPreview,
                FreezeFailed => LoadPreview,
                BroadcastAccepted => LoadPreview,
                BroadcastRejected => LoadPreview,
                BroadcastAmbiguous => LoadPreview,
                StatusConfirmed => LoadPreview,
                StatusFailed => LoadPreview,
                StatusPending => LoadPreview,
                StatusUnknown => LoadPreview,
            }
            ValidatePreview {
                StartPreviewLoad => ValidatePreview,
                PreviewLoaded => ValidatePreview,
                PreviewValid => Resimulate,
                PreviewRejected => NeedsPreview,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => ValidatePreview,
                ResimulationPassed => ValidatePreview,
                ResimulationFailed => ValidatePreview,
                IdentityVerified => ValidatePreview,
                IdentityMismatch => ValidatePreview,
                ClaimAcquired => ValidatePreview,
                ClaimRejected => ValidatePreview,
                SignerRejected => ValidatePreview,
                SignedVerified => ValidatePreview,
                SignatureInvalid => ValidatePreview,
                Frozen => ValidatePreview,
                FreezeFailed => ValidatePreview,
                BroadcastAccepted => ValidatePreview,
                BroadcastRejected => ValidatePreview,
                BroadcastAmbiguous => ValidatePreview,
                StatusConfirmed => ValidatePreview,
                StatusFailed => ValidatePreview,
                StatusPending => ValidatePreview,
                StatusUnknown => ValidatePreview,
            }
            Resimulate {
                StartPreviewLoad => Resimulate,
                PreviewLoaded => Resimulate,
                PreviewValid => Resimulate,
                PreviewRejected => NeedsPreview,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => Resimulate,
                ResimulationPassed => ReadyToSign,
                ResimulationFailed => SimulationFailed,
                IdentityVerified => Resimulate,
                IdentityMismatch => Rejected,
                ClaimAcquired => Resimulate,
                ClaimRejected => Resimulate,
                SignerRejected => Resimulate,
                SignedVerified => Resimulate,
                SignatureInvalid => Resimulate,
                Frozen => Resimulate,
                FreezeFailed => Resimulate,
                BroadcastAccepted => Resimulate,
                BroadcastRejected => Resimulate,
                BroadcastAmbiguous => Resimulate,
                StatusConfirmed => Resimulate,
                StatusFailed => Resimulate,
                StatusPending => Resimulate,
                StatusUnknown => Resimulate,
            }
            ReadyToSign {
                StartPreviewLoad => ReadyToSign,
                PreviewLoaded => ReadyToSign,
                PreviewValid => ReadyToSign,
                PreviewRejected => ReadyToSign,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => ReadyToSign,
                ResimulationPassed => ReadyToSign,
                ResimulationFailed => ReadyToSign,
                IdentityVerified => IdentityChecked,
                IdentityMismatch => Rejected,
                ClaimAcquired => ReadyToSign,
                ClaimRejected => ReadyToSign,
                SignerRejected => ReadyToSign,
                SignedVerified => ReadyToSign,
                SignatureInvalid => ReadyToSign,
                Frozen => ReadyToSign,
                FreezeFailed => ReadyToSign,
                BroadcastAccepted => ReadyToSign,
                BroadcastRejected => ReadyToSign,
                BroadcastAmbiguous => ReadyToSign,
                StatusConfirmed => ReadyToSign,
                StatusFailed => ReadyToSign,
                StatusPending => ReadyToSign,
                StatusUnknown => ReadyToSign,
            }
            IdentityChecked {
                StartPreviewLoad => IdentityChecked,
                PreviewLoaded => IdentityChecked,
                PreviewValid => IdentityChecked,
                PreviewRejected => IdentityChecked,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => IdentityChecked,
                ResimulationPassed => IdentityChecked,
                ResimulationFailed => IdentityChecked,
                IdentityVerified => IdentityChecked,
                IdentityMismatch => Rejected,
                ClaimAcquired => Claimed,
                ClaimRejected => NeedsPreview,
                SignerRejected => IdentityChecked,
                SignedVerified => IdentityChecked,
                SignatureInvalid => IdentityChecked,
                Frozen => IdentityChecked,
                FreezeFailed => IdentityChecked,
                BroadcastAccepted => IdentityChecked,
                BroadcastRejected => IdentityChecked,
                BroadcastAmbiguous => IdentityChecked,
                StatusConfirmed => IdentityChecked,
                StatusFailed => IdentityChecked,
                StatusPending => IdentityChecked,
                StatusUnknown => IdentityChecked,
            }
            Claimed {
                StartPreviewLoad => Claimed,
                PreviewLoaded => Claimed,
                PreviewValid => Claimed,
                PreviewRejected => Claimed,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => Claimed,
                ResimulationPassed => Claimed,
                ResimulationFailed => Claimed,
                IdentityVerified => Claimed,
                IdentityMismatch => Claimed,
                ClaimAcquired => Claimed,
                ClaimRejected => Claimed,
                SignerRejected => Rejected,
                SignedVerified => SignedVerified,
                SignatureInvalid => Failed,
                Frozen => Claimed,
                FreezeFailed => Claimed,
                BroadcastAccepted => Claimed,
                BroadcastRejected => Claimed,
                BroadcastAmbiguous => Claimed,
                StatusConfirmed => Claimed,
                StatusFailed => Claimed,
                StatusPending => Claimed,
                StatusUnknown => Claimed,
            }
            SignedVerified {
                StartPreviewLoad => SignedVerified,
                PreviewLoaded => SignedVerified,
                PreviewValid => SignedVerified,
                PreviewRejected => SignedVerified,
                PreviewExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                PrerequisiteMissing => SignedVerified,
                ResimulationPassed => SignedVerified,
                ResimulationFailed => SignedVerified,
                IdentityVerified => SignedVerified,
                IdentityMismatch => SignedVerified,
                ClaimAcquired => SignedVerified,
                ClaimRejected => SignedVerified,
                SignerRejected => SignedVerified,
                SignedVerified => SignedVerified,
                SignatureInvalid => SignedVerified,
                Frozen => Frozen,
                FreezeFailed => Failed,
                BroadcastAccepted => SignedVerified,
                BroadcastRejected => SignedVerified,
                BroadcastAmbiguous => SignedVerified,
                StatusConfirmed => SignedVerified,
                StatusFailed => SignedVerified,
                StatusPending => SignedVerified,
                StatusUnknown => SignedVerified,
            }
            Frozen {
                StartPreviewLoad => Frozen,
                PreviewLoaded => Frozen,
                PreviewValid => Frozen,
                PreviewRejected => Frozen,
                PreviewExpired => Unknown,
                ClockRegressed => Unknown,
                PrerequisiteMissing => Frozen,
                ResimulationPassed => Frozen,
                ResimulationFailed => Frozen,
                IdentityVerified => Frozen,
                IdentityMismatch => Frozen,
                ClaimAcquired => Frozen,
                ClaimRejected => Frozen,
                SignerRejected => Frozen,
                SignedVerified => Frozen,
                SignatureInvalid => Frozen,
                Frozen => Frozen,
                FreezeFailed => Frozen,
                BroadcastAccepted => Submitted,
                BroadcastRejected => Rejected,
                BroadcastAmbiguous => Unknown,
                StatusConfirmed => Frozen,
                StatusFailed => Frozen,
                StatusPending => Frozen,
                StatusUnknown => Frozen,
            }
            Submitted {
                StartPreviewLoad => Submitted,
                PreviewLoaded => Submitted,
                PreviewValid => Submitted,
                PreviewRejected => Submitted,
                PreviewExpired => Unknown,
                ClockRegressed => Unknown,
                PrerequisiteMissing => Submitted,
                ResimulationPassed => Submitted,
                ResimulationFailed => Submitted,
                IdentityVerified => Submitted,
                IdentityMismatch => Submitted,
                ClaimAcquired => Submitted,
                ClaimRejected => Submitted,
                SignerRejected => Submitted,
                SignedVerified => Submitted,
                SignatureInvalid => Submitted,
                Frozen => Submitted,
                FreezeFailed => Submitted,
                BroadcastAccepted => Submitted,
                BroadcastRejected => Submitted,
                BroadcastAmbiguous => Submitted,
                StatusConfirmed => Confirmed,
                StatusFailed => Failed,
                StatusPending => Submitted,
                StatusUnknown => Unknown,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Approve write-step command operation: write intent, allowance/Skip
    /// answer and execute gate for the single approve step. Every other cell
    /// is an explicit reject returning `None` with no self-loop.
    pub approve_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal {
            Intent, Skipped, Preview, Execute, Reissue, Report, Refused,
        }
        events {
            Begin, Intent, Skipped, Preview, Execute, Reissue, Report, Refuse,
        }
        open {}
        transitions {
            Requested {
                Begin => Classifying,
            }
            Classifying {
                Intent => Intent,
                Skipped => Skipped,
                Preview => Preview,
                Execute => Execute,
                Reissue => Reissue,
                Report => Report,
                Refuse => Refused,
            }
        }
        reject {
            Requested {
                Intent, Skipped, Preview, Execute, Reissue, Report, Refuse,
            }
            Classifying { Begin }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Burn write-step command operation: burn write intent and source
    /// allowance gate, preview permit, execute/reissue gate and stale-digest
    /// reissue report projection for the single burn step. Every other cell is
    /// an explicit reject returning `None` with no self-loop.
    pub burn_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal {
            Intent, Preview, Execute, Reissue, Report, Refused,
        }
        events {
            Begin, Intent, Preview, Execute, Reissue, Report, Refuse,
        }
        open {}
        transitions {
            Requested {
                Begin => Classifying,
            }
            Classifying {
                Intent => Intent,
                Preview => Preview,
                Execute => Execute,
                Reissue => Reissue,
                Report => Report,
                Refuse => Refused,
            }
        }
        reject {
            Requested {
                Intent, Preview, Execute, Reissue, Report, Refuse,
            }
            Classifying { Begin }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Receive write-step command operation: receive write-intent validation,
    /// preview permit, execute/reissue gate and stale-digest reissue report
    /// projection for the single receive step. Every other cell is an explicit
    /// reject returning `None` with no self-loop.
    pub receive_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal {
            Intent, Preview, Execute, Reissue, Report, Refused,
        }
        events {
            Begin, Intent, Preview, Execute, Reissue, Report, Refuse,
        }
        open {}
        transitions {
            Requested {
                Begin => Classifying,
            }
            Classifying {
                Intent => Intent,
                Preview => Preview,
                Execute => Execute,
                Reissue => Reissue,
                Report => Report,
                Refuse => Refused,
            }
        }
        reject {
            Requested {
                Intent, Preview, Execute, Reissue, Report, Refuse,
            }
            Classifying { Begin }
        }
    }
}

/// True only for the declared legitimate self-loop: polling a submitted step
/// status keeps waiting in `Submitted` until a terminal status answer arrives.
fn valid_execution_self_transition(
    state: bridge_step_execution_flow::State,
    event: bridge_step_execution_flow::Event,
) -> bool {
    matches!(
        (state, event),
        (
            bridge_step_execution_flow::State::Submitted,
            bridge_step_execution_flow::Event::StatusPending
        )
    )
}

/// Typed answer of the single-use ClaimStepPreview operation consumed by the
/// bridge write-step task. The store owns the locked compare/claim decision;
/// the task only projects the declared answer into its execution machine and
/// advances the durable step progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimStepPreviewAnswer {
    Claimed(BridgePreviewRecord),
    AlreadyClaimed,
    ExpiredAtClaim,
    StalePointer,
    PointerMismatch,
    RevisionConflict,
    IllegalTransition,
}

/// Declared input for the single approve write-step operation. It owns the
/// approve write intent, the Skip answer from an observed sufficient allowance,
/// the execute gate for one confirmed digest/preview, and the stale-digest
/// reissue report projection.
#[derive(Debug, Clone)]
pub enum ApproveInput<'a> {
    Intent {
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        route: BridgeRoute,
        payer: ChainAccountAddress,
        recipient: BridgeRecipient,
        allowance: UsdcAmount,
        now: Timestamp,
    },
    Allowance {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
        sufficient: bool,
        now: Timestamp,
    },
    Gate {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
        digest: BridgeDigest,
        replaceable: bool,
    },
    ReissueReport {
        fresh: BridgeReport,
        old_digest: BridgeDigest,
    },
}

/// Typed answer of the single approve write-step operation.
#[derive(Debug, Clone)]
pub enum ApproveOutcome {
    Intent(BridgeTransferRecord),
    Skipped(BridgeReport),
    Preview(BridgeTransferTask),
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
    Refused(BridgeError),
}

impl ApproveOutcome {
    pub fn terminal_state(&self) -> approve_flow::State {
        match self {
            Self::Intent(_) => approve_flow::State::Intent,
            Self::Skipped(_) => approve_flow::State::Skipped,
            Self::Preview(_) => approve_flow::State::Preview,
            Self::Execute(_) => approve_flow::State::Execute,
            Self::Reissue(_) => approve_flow::State::Reissue,
            Self::Report(_) => approve_flow::State::Report,
            Self::Refused(_) => approve_flow::State::Refused,
        }
    }

    pub fn into_record(self) -> Result<BridgeTransferRecord, BridgeError> {
        match self {
            Self::Intent(record) => Ok(record),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_approve(other.terminal_state())),
        }
    }

    pub fn into_report(self) -> Result<BridgeReport, BridgeError> {
        match self {
            Self::Skipped(report) | Self::Report(report) => Ok(report),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_approve(other.terminal_state())),
        }
    }

    pub fn into_preview_task(self) -> Result<BridgeTransferTask, BridgeError> {
        match self {
            Self::Preview(task) => Ok(task),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_approve(other.terminal_state())),
        }
    }

    pub fn into_gate_task(self) -> Result<ApproveGateTask, BridgeError> {
        match self {
            Self::Execute(task) => Ok(ApproveGateTask::Execute(task)),
            Self::Reissue(task) => Ok(ApproveGateTask::Reissue(task)),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_approve(other.terminal_state())),
        }
    }
}

/// Execute-gate answer of the approve write-step operation.
#[derive(Debug, Clone)]
pub enum ApproveGateTask {
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
}

fn contract_violation_for_approve(_state: approve_flow::State) -> BridgeError {
    contract_violation()
}

/// The single public approve write-step operation handle. It answers approve
/// write intent, Skip/Preview, execute gate/Reissue and the stale-digest
/// reissue report without performing any I/O or reading a clock.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ApproveTask;

impl ApproveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ApproveInput<'_>) -> ApproveOutcome {
        let state = approve_flow::State::Requested
            .step(approve_flow::Event::Begin)
            .expect("approve_flow accepts Begin from Requested");
        let (outcome, event) = match judge_approve(input) {
            Ok(JudgedApprove::Intent(record)) => {
                (ApproveOutcome::Intent(record), approve_flow::Event::Intent)
            }
            Ok(JudgedApprove::Skipped(report)) => (
                ApproveOutcome::Skipped(report),
                approve_flow::Event::Skipped,
            ),
            Ok(JudgedApprove::Preview(task)) => {
                (ApproveOutcome::Preview(task), approve_flow::Event::Preview)
            }
            Ok(JudgedApprove::Execute(task)) => {
                (ApproveOutcome::Execute(task), approve_flow::Event::Execute)
            }
            Ok(JudgedApprove::Reissue(task)) => {
                (ApproveOutcome::Reissue(task), approve_flow::Event::Reissue)
            }
            Ok(JudgedApprove::Report(report)) => {
                (ApproveOutcome::Report(report), approve_flow::Event::Report)
            }
            Err(error) => (ApproveOutcome::Refused(error), approve_flow::Event::Refuse),
        };
        let terminal = state
            .step(event)
            .expect("approve_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

enum JudgedApprove {
    Intent(BridgeTransferRecord),
    Skipped(BridgeReport),
    Preview(BridgeTransferTask),
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
}

fn judge_approve(input: ApproveInput<'_>) -> Result<JudgedApprove, BridgeError> {
    match input {
        ApproveInput::Intent {
            transfer_id,
            source_request_id,
            route,
            payer,
            recipient,
            allowance,
            now,
        } => approve_intent_record(
            transfer_id,
            source_request_id,
            route,
            payer,
            recipient,
            allowance,
            now,
        )
        .map(JudgedApprove::Intent),
        ApproveInput::Allowance {
            record,
            step_account,
            sufficient,
            now,
        } => {
            if sufficient {
                return approve_skipped_report(record, now).map(JudgedApprove::Skipped);
            }
            let task = BridgeTransferTask::new(
                record.clone(),
                BridgeWriteStep::Approve,
                step_account.clone(),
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
            Ok(JudgedApprove::Preview(task))
        }
        ApproveInput::Gate {
            record,
            step_account,
            digest,
            replaceable,
        } => {
            let stale_pointer = record.approve().state() == BridgeStepState::Simulated
                && record
                    .approve()
                    .current_preview_digest()
                    .is_some_and(|current| current != digest);
            if stale_pointer && replaceable {
                let task = BridgeTransferTask::new(
                    record.clone(),
                    BridgeWriteStep::Approve,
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
                return Ok(JudgedApprove::Reissue(task));
            }
            let task = BridgeTransferTask::new(
                record.clone(),
                BridgeWriteStep::Approve,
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
            Ok(JudgedApprove::Execute(task))
        }
        ApproveInput::ReissueReport { fresh, old_digest } => {
            BridgeTransferTask::reissued_preview_report(fresh, old_digest)
                .map(JudgedApprove::Report)
        }
    }
}

fn approve_intent_record(
    transfer_id: BridgeTransferId,
    source_request_id: RequestId,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    allowance: UsdcAmount,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    if route.source().evm_chain_id().is_none()
        || payer.chain() != route.source()
        || !matches!(payer.address(), ChainAddress::Evm(_))
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Approve,
            false,
            "fix the bridge request before retrying",
        ));
    }
    let approve = BridgeStepRecord::new(
        BridgeWriteStep::Approve,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the bridge request before retrying",
        )
    })?;
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the bridge request before retrying",
        )
    })?;
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the bridge request before retrying",
        )
    })?;
    BridgeTransferRecord::new(
        transfer_id,
        route,
        source_request_id,
        payer,
        recipient,
        allowance,
        BridgeMode::Standard,
        UsdcFee::ZERO,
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
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the bridge request before retrying",
        )
    })
}

fn approve_skipped_report(
    record: &BridgeTransferRecord,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let source_tx = record
        .burn_tx()
        .cloned()
        .or_else(|| record.burn().tx().cloned())
        .or_else(|| record.approve().tx().cloned());
    let mut missing = Vec::new();
    let mut push = |field: &str, reason: &str| -> Result<(), BridgeError> {
        missing.push(BridgeFieldReason::new(field, reason).map_err(|_| contract_violation())?);
        Ok(())
    };
    if record.transfer_id().as_str().is_empty() {
        push("transferId", "not present for this result")?;
    }
    let fields: [(&str, bool, &str); 11] = [
        ("route", false, "not present for this result"),
        ("mode", false, "not present for this result"),
        ("amount", false, "not present for this result"),
        ("quote", true, "not present for this result"),
        (
            "sourceTx",
            source_tx.is_none(),
            "not present for this result",
        ),
        ("destinationTx", true, "not present for this result"),
        (
            "messageId",
            record.message_id().is_none(),
            "not present for this result",
        ),
        ("attestation", true, "not present for this result"),
        (
            "confirmationDigest",
            true,
            "approval skipped; no preview digest is issued",
        ),
        (
            "expiresAt",
            true,
            "approval skipped; no preview expiry is issued",
        ),
        ("nextStep", false, "not present for this result"),
    ];
    for (field, missing_field, reason) in fields {
        if missing_field {
            push(field, reason)?;
        }
    }
    BridgeReport::new(
        BridgeCommand::Approve,
        BridgeStepResult::Completed,
        SubmittedState::False,
        BridgeTransferStatus::ApproveSkipped,
        Some(record.transfer_id().clone()),
        Some(record.route()),
        Some(record.mode()),
        Some(record.amount()),
        None,
        source_tx,
        None,
        record.message_id(),
        None,
        None,
        None,
        Some(BridgeNextStep::Burn),
        None,
        vec!["approval skipped: existing allowance covers the requested amount".to_string()],
        missing,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Project,
            false,
            "rebuild the bridge report with consistent fields",
        )
    })
}

/// Typed source allowance fact for the single burn write-step operation.
/// The EVM allowance operation answers the decision; the bridge burn
/// operation maps it to the burn approval prerequisite or named refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BurnAllowanceDecision {
    NotRequired,
    Skipped,
    ExactAmount,
    UnsupportedSource,
    WrongSpender,
}

/// Declared input for the single burn write-step operation. It owns the burn
/// write intent and approval prerequisite, the simulate preview permit, the
/// execute/reissue gate and the stale-digest reissue report projection.
#[derive(Debug, Clone)]
pub enum BurnInput<'a> {
    Intent {
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        route: BridgeRoute,
        payer: ChainAccountAddress,
        recipient: BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        allowance: BurnAllowanceDecision,
        now: Timestamp,
    },
    Preview {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
    },
    Gate {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
        digest: BridgeDigest,
        replaceable: bool,
    },
    ReissueReport {
        fresh: BridgeReport,
        old_digest: BridgeDigest,
    },
}

/// Typed answer of the single burn write-step operation.
#[derive(Debug, Clone)]
pub enum BurnOutcome {
    Intent(BridgeTransferRecord),
    Preview(BridgeTransferTask),
    Execute(BurnExecutionTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
    Refused(BridgeError),
}

impl BurnOutcome {
    pub fn terminal_state(&self) -> burn_flow::State {
        match self {
            Self::Intent(_) => burn_flow::State::Intent,
            Self::Preview(_) => burn_flow::State::Preview,
            Self::Execute(_) => burn_flow::State::Execute,
            Self::Reissue(_) => burn_flow::State::Reissue,
            Self::Report(_) => burn_flow::State::Report,
            Self::Refused(_) => burn_flow::State::Refused,
        }
    }

    pub fn into_record(self) -> Result<BridgeTransferRecord, BridgeError> {
        match self {
            Self::Intent(record) => Ok(record),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_burn(other.terminal_state())),
        }
    }

    pub fn into_preview_task(self) -> Result<BridgeTransferTask, BridgeError> {
        match self {
            Self::Preview(task) => Ok(task),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_burn(other.terminal_state())),
        }
    }

    pub fn into_gate_task(self) -> Result<BurnGateTask, BridgeError> {
        match self {
            Self::Execute(execution) => Ok(BurnGateTask::Execute(execution)),
            Self::Reissue(task) => Ok(BurnGateTask::Reissue(task)),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_burn(other.terminal_state())),
        }
    }

    pub fn into_report(self) -> Result<BridgeReport, BridgeError> {
        match self {
            Self::Report(report) => Ok(report),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_burn(other.terminal_state())),
        }
    }
}

/// Execute-gate answer of the burn write-step operation. The Solana source
/// burn exception declares whether the main-slot identity must be verified
/// and a one-time event account allocated before re-simulating with the
/// actual public key; allocation is not signing.
#[derive(Debug, Clone)]
pub struct BurnExecutionTask {
    task: BridgeTransferTask,
    requires_event_account: bool,
}

impl BurnExecutionTask {
    pub fn requires_event_account(&self) -> bool {
        self.requires_event_account
    }

    pub fn task(&self) -> &BridgeTransferTask {
        &self.task
    }

    pub fn into_task(self) -> BridgeTransferTask {
        self.task
    }
}

#[derive(Debug, Clone)]
pub enum BurnGateTask {
    Execute(BurnExecutionTask),
    Reissue(BridgeTransferTask),
}

fn contract_violation_for_burn(_state: burn_flow::State) -> BridgeError {
    contract_violation()
}

/// The single public burn write-step operation handle. It answers burn write
/// intent, the preview permit, the execute/reissue gate and stale-digest
/// reissue report projection without performing any I/O or reading a clock.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BurnTask;

impl BurnTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: BurnInput<'_>) -> BurnOutcome {
        let state = burn_flow::State::Requested
            .step(burn_flow::Event::Begin)
            .expect("burn_flow accepts Begin from Requested");
        let (outcome, event) = match judge_burn(input) {
            Ok(JudgedBurn::Intent(record)) => {
                (BurnOutcome::Intent(record), burn_flow::Event::Intent)
            }
            Ok(JudgedBurn::Preview(task)) => {
                (BurnOutcome::Preview(task), burn_flow::Event::Preview)
            }
            Ok(JudgedBurn::Execute(execution)) => {
                (BurnOutcome::Execute(execution), burn_flow::Event::Execute)
            }
            Ok(JudgedBurn::Reissue(task)) => {
                (BurnOutcome::Reissue(task), burn_flow::Event::Reissue)
            }
            Ok(JudgedBurn::Report(report)) => {
                (BurnOutcome::Report(report), burn_flow::Event::Report)
            }
            Err(error) => (BurnOutcome::Refused(error), burn_flow::Event::Refuse),
        };
        let terminal = state
            .step(event)
            .expect("burn_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

enum JudgedBurn {
    Intent(BridgeTransferRecord),
    Preview(BridgeTransferTask),
    Execute(BurnExecutionTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
}

fn judge_burn(input: BurnInput<'_>) -> Result<JudgedBurn, BridgeError> {
    match input {
        BurnInput::Intent {
            transfer_id,
            source_request_id,
            route,
            payer,
            recipient,
            amount,
            mode,
            fee_bound,
            allowance,
            now,
        } => {
            let approve_state = match allowance {
                BurnAllowanceDecision::NotRequired | BurnAllowanceDecision::Skipped => {
                    BridgeStepState::Skipped
                }
                BurnAllowanceDecision::ExactAmount => {
                    return Err(bridge_error(
                        BridgeErrorCode::ApprovalRequired,
                        BridgeStage::Burn,
                        false,
                        "execute the approve step for the exact spender and amount before burning",
                    ));
                }
                BurnAllowanceDecision::UnsupportedSource => {
                    return Err(bridge_error(
                        BridgeErrorCode::UnsupportedNetwork,
                        BridgeStage::Burn,
                        false,
                        "use the approved Ethereum Mainnet or Arbitrum One profile endpoint",
                    ));
                }
                BurnAllowanceDecision::WrongSpender => {
                    return Err(bridge_error(
                        BridgeErrorCode::WrongMint,
                        BridgeStage::Burn,
                        false,
                        "use only the profile native USDC token and designated CCTP spender",
                    ));
                }
            };
            burn_intent_record(
                transfer_id,
                source_request_id,
                route,
                payer,
                recipient,
                amount,
                mode,
                fee_bound,
                approve_state,
                now,
            )
            .map(JudgedBurn::Intent)
        }
        BurnInput::Preview {
            record,
            step_account,
        } => BridgeTransferTask::new(
            record.clone(),
            BridgeWriteStep::Burn,
            step_account.clone(),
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
        })
        .map(JudgedBurn::Preview),
        BurnInput::Gate {
            record,
            step_account,
            digest,
            replaceable,
        } => {
            let stale_pointer = record.burn().state() == BridgeStepState::Simulated
                && record
                    .burn()
                    .current_preview_digest()
                    .is_some_and(|current| current != digest);
            if stale_pointer && replaceable {
                let task = BridgeTransferTask::new(
                    record.clone(),
                    BridgeWriteStep::Burn,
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
                return Ok(JudgedBurn::Reissue(task));
            }
            let task = BridgeTransferTask::new(
                record.clone(),
                BridgeWriteStep::Burn,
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
            Ok(JudgedBurn::Execute(BurnExecutionTask {
                task,
                requires_event_account: record.route().source() == BridgeChain::SolanaMainnetBeta,
            }))
        }
        BurnInput::ReissueReport { fresh, old_digest } => {
            BridgeTransferTask::reissued_preview_report(fresh, old_digest).map(JudgedBurn::Report)
        }
    }
}

fn burn_intent_record(
    transfer_id: BridgeTransferId,
    source_request_id: RequestId,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    approve_state: BridgeStepState,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let precheck_error = || {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the bridge request before retrying",
        )
    };
    let approve = BridgeStepRecord::new(BridgeWriteStep::Approve, approve_state, None, None)
        .map_err(|_| precheck_error())?;
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| precheck_error())?;
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .map_err(|_| precheck_error())?;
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
    .map_err(|_| precheck_error())
}

/// Validated receive write intent: the destination payer/route and message
/// selection have been checked against the durable record, carrying the
/// effective recorded message identity used by the preview and proof flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiveIntent {
    effective_message_id: MessageId,
}

impl ReceiveIntent {
    pub fn effective_message_id(&self) -> MessageId {
        self.effective_message_id
    }
}

/// Declared input for the single receive write-step operation. It owns receive
/// write-intent validation, the simulate preview permit, the execute/reissue
/// gate and the stale-digest reissue report projection.
#[derive(Debug, Clone)]
pub enum ReceiveInput<'a> {
    Intent {
        record: &'a BridgeTransferRecord,
        destination: BridgeChain,
        payer: &'a ChainAccountAddress,
        message_id: Option<MessageId>,
    },
    Preview {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
    },
    Gate {
        record: &'a BridgeTransferRecord,
        step_account: &'a ChainAccountAddress,
        digest: BridgeDigest,
        replaceable: bool,
    },
    ReissueReport {
        fresh: BridgeReport,
        old_digest: BridgeDigest,
    },
}

/// Typed answer of the single receive write-step operation.
#[derive(Debug, Clone)]
pub enum ReceiveOutcome {
    Intent(ReceiveIntent),
    Preview(BridgeTransferTask),
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
    Refused(BridgeError),
}

impl ReceiveOutcome {
    pub fn terminal_state(&self) -> receive_flow::State {
        match self {
            Self::Intent(_) => receive_flow::State::Intent,
            Self::Preview(_) => receive_flow::State::Preview,
            Self::Execute(_) => receive_flow::State::Execute,
            Self::Reissue(_) => receive_flow::State::Reissue,
            Self::Report(_) => receive_flow::State::Report,
            Self::Refused(_) => receive_flow::State::Refused,
        }
    }

    pub fn into_intent(self) -> Result<ReceiveIntent, BridgeError> {
        match self {
            Self::Intent(intent) => Ok(intent),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_receive(other.terminal_state())),
        }
    }

    pub fn into_preview_task(self) -> Result<BridgeTransferTask, BridgeError> {
        match self {
            Self::Preview(task) => Ok(task),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_receive(other.terminal_state())),
        }
    }

    pub fn into_gate_task(self) -> Result<ReceiveGateTask, BridgeError> {
        match self {
            Self::Execute(task) => Ok(ReceiveGateTask::Execute(task)),
            Self::Reissue(task) => Ok(ReceiveGateTask::Reissue(task)),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_receive(other.terminal_state())),
        }
    }

    pub fn into_report(self) -> Result<BridgeReport, BridgeError> {
        match self {
            Self::Report(report) => Ok(report),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for_receive(other.terminal_state())),
        }
    }
}

/// Execute-gate answer of the receive write-step operation.
#[derive(Debug, Clone)]
pub enum ReceiveGateTask {
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
}

fn contract_violation_for_receive(_state: receive_flow::State) -> BridgeError {
    contract_violation()
}

/// The single public receive write-step operation handle. It answers receive
/// write intent, the preview permit, the execute/reissue gate and stale-digest
/// reissue report projection without performing any I/O or reading a clock.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReceiveTask;

impl ReceiveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ReceiveInput<'_>) -> ReceiveOutcome {
        let state = receive_flow::State::Requested
            .step(receive_flow::Event::Begin)
            .expect("receive_flow accepts Begin from Requested");
        let (outcome, event) = match judge_receive(input) {
            Ok(JudgedReceive::Intent(intent)) => {
                (ReceiveOutcome::Intent(intent), receive_flow::Event::Intent)
            }
            Ok(JudgedReceive::Preview(task)) => {
                (ReceiveOutcome::Preview(task), receive_flow::Event::Preview)
            }
            Ok(JudgedReceive::Execute(task)) => {
                (ReceiveOutcome::Execute(task), receive_flow::Event::Execute)
            }
            Ok(JudgedReceive::Reissue(task)) => {
                (ReceiveOutcome::Reissue(task), receive_flow::Event::Reissue)
            }
            Ok(JudgedReceive::Report(report)) => {
                (ReceiveOutcome::Report(report), receive_flow::Event::Report)
            }
            Err(error) => (ReceiveOutcome::Refused(error), receive_flow::Event::Refuse),
        };
        let terminal = state
            .step(event)
            .expect("receive_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

enum JudgedReceive {
    Intent(ReceiveIntent),
    Preview(BridgeTransferTask),
    Execute(BridgeTransferTask),
    Reissue(BridgeTransferTask),
    Report(BridgeReport),
}

fn judge_receive(input: ReceiveInput<'_>) -> Result<JudgedReceive, BridgeError> {
    match input {
        ReceiveInput::Intent {
            record,
            destination,
            payer,
            message_id,
        } => {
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
            let effective_message = effective_message_id(record).unwrap_or(recorded_message);
            if let Some(selected) = message_id {
                let mut candidates = vec![recorded_message];
                if effective_message != recorded_message {
                    candidates.push(effective_message);
                }
                if !matches!(
                    SelectMessageTask::new().run(SelectMessageInput {
                        candidates,
                        selected: Some(selected),
                    }),
                    SelectMessageOutcome::Selected(_)
                ) {
                    return Err(bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Receive,
                        false,
                        "message-id must match the effective recorded transfer message",
                    ));
                }
            }
            Ok(JudgedReceive::Intent(ReceiveIntent {
                effective_message_id: effective_message,
            }))
        }
        ReceiveInput::Preview {
            record,
            step_account,
        } => BridgeTransferTask::new(
            record.clone(),
            BridgeWriteStep::Receive,
            step_account.clone(),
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
        })
        .map(JudgedReceive::Preview),
        ReceiveInput::Gate {
            record,
            step_account,
            digest,
            replaceable,
        } => {
            let stale_pointer = record.receive().state() == BridgeStepState::Simulated
                && record
                    .receive()
                    .current_preview_digest()
                    .is_some_and(|current| current != digest);
            if stale_pointer && replaceable {
                let task = BridgeTransferTask::new(
                    record.clone(),
                    BridgeWriteStep::Receive,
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
                return Ok(JudgedReceive::Reissue(task));
            }
            let task = BridgeTransferTask::new(
                record.clone(),
                BridgeWriteStep::Receive,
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
            Ok(JudgedReceive::Execute(task))
        }
        ReceiveInput::ReissueReport { fresh, old_digest } => {
            BridgeTransferTask::reissued_preview_report(fresh, old_digest)
                .map(JudgedReceive::Report)
        }
    }
}

/// Next task requirement emitted by a bridge write-step session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeTaskRequirement {
    SimulateStep {
        step: BridgeWriteStep,
    },
    StorePreview {
        record: BridgePreviewRecord,
    },
    LoadPreview {
        digest: BridgeDigest,
    },
    ResimulateStep {
        step: BridgeWriteStep,
        digest: BridgeDigest,
    },
    CheckSignerIdentity {
        chain: BridgeChain,
        slot: SignerKeySlot,
        scheme: SignatureScheme,
    },
    ClaimPreview {
        digest: BridgeDigest,
        expected_revision: Revision,
    },
    SignStep {
        step: BridgeWriteStep,
        digest: BridgeDigest,
        chain: BridgeChain,
        slot: SignerKeySlot,
        scheme: SignatureScheme,
    },
    PersistFrozenSignature {
        step: BridgeWriteStep,
        digest: BridgeDigest,
    },
    BroadcastFrozen {
        step: BridgeWriteStep,
        digest: BridgeDigest,
    },
    CheckStepStatus {
        step: BridgeWriteStep,
        tx: BridgeTransactionIdentity,
    },
}

/// One decision step: either the next task requirement or the unique terminal
/// sealed report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeTaskStep {
    NextTask(BridgeTaskRequirement),
    Terminal(BridgeReport),
}

struct ReportParts {
    status: BridgeTransferStatus,
    step_result: BridgeStepResult,
    submitted: SubmittedState,
    source_tx: Option<BridgeTransactionIdentity>,
    destination_tx: Option<BridgeTransactionIdentity>,
    message_id: Option<MessageId>,
    confirmation_digest: Option<BridgeDigest>,
    expires_at: Option<Timestamp>,
    next_step: BridgeNextStep,
    error: Option<BridgeError>,
    warnings: Vec<String>,
    observed_at: Timestamp,
}

fn command_for_step(step: BridgeWriteStep) -> BridgeCommand {
    match step {
        BridgeWriteStep::Approve => BridgeCommand::Approve,
        BridgeWriteStep::Burn => BridgeCommand::Burn,
        BridgeWriteStep::Receive => BridgeCommand::Receive,
    }
}

fn simulated_status(step: BridgeWriteStep) -> (BridgeTransferStatus, BridgeNextStep) {
    match step {
        BridgeWriteStep::Approve => (
            BridgeTransferStatus::ApproveSimulated,
            BridgeNextStep::Approve,
        ),
        BridgeWriteStep::Burn => (BridgeTransferStatus::BurnSimulated, BridgeNextStep::Burn),
        BridgeWriteStep::Receive => (
            BridgeTransferStatus::ReceiveSimulated,
            BridgeNextStep::Receive,
        ),
    }
}

fn failed_status(step: BridgeWriteStep) -> (BridgeTransferStatus, BridgeNextStep) {
    match step {
        BridgeWriteStep::Approve => (BridgeTransferStatus::Failed, BridgeNextStep::FixInput),
        BridgeWriteStep::Burn => (BridgeTransferStatus::BurnFailed, BridgeNextStep::Burn),
        BridgeWriteStep::Receive => (BridgeTransferStatus::ReceiveFailed, BridgeNextStep::Receive),
    }
}

fn unknown_status(step: BridgeWriteStep) -> (BridgeTransferStatus, BridgeNextStep) {
    match step {
        BridgeWriteStep::Approve => (
            BridgeTransferStatus::ManualIntervention,
            BridgeNextStep::ManualIntervention,
        ),
        BridgeWriteStep::Burn => (
            BridgeTransferStatus::BurnUnknown,
            BridgeNextStep::CheckStatus,
        ),
        BridgeWriteStep::Receive => (
            BridgeTransferStatus::ReceiveUnknown,
            BridgeNextStep::CheckStatus,
        ),
    }
}

fn confirmed_status(step: BridgeWriteStep) -> (BridgeTransferStatus, BridgeNextStep) {
    match step {
        BridgeWriteStep::Approve => (BridgeTransferStatus::ApproveConfirmed, BridgeNextStep::Burn),
        BridgeWriteStep::Burn => (
            BridgeTransferStatus::BurnConfirmed,
            BridgeNextStep::WaitForAttestation,
        ),
        BridgeWriteStep::Receive => (BridgeTransferStatus::Completed, BridgeNextStep::Complete),
    }
}

/// Host-facing bridge write-step decision session.
#[derive(Debug, Clone)]
pub struct BridgeTransferTask {
    record: BridgeTransferRecord,
    step: BridgeWriteStep,
    step_account: ChainAccountAddress,
    mode: BridgeRequestMode,
    authority: BridgeExecutionAuthority,
    simulation: bridge_step_simulation_flow::State,
    execution: bridge_step_execution_flow::State,
    preview: Option<BridgeStepPreview>,
    preview_record: Option<BridgePreviewRecord>,
    usable_digest: Option<BridgeDigest>,
    preview_stored: bool,
    loaded_issued_at: Option<Timestamp>,
    loaded_expires_at: Option<Timestamp>,
    expected_message_id: Option<MessageId>,
    requested_digest: Option<BridgeDigest>,
    pending_tx: Option<BridgeTransactionIdentity>,
    claimed_digest: Option<BridgeDigest>,
    consumed_digests: BTreeSet<BridgeDigest>,
    last_clock: Option<Timestamp>,
    last_error: Option<BridgeError>,
    contract_errors: Vec<BridgeError>,
    terminated: bool,
}

impl BridgeTransferTask {
    /// Admit one write step from a durable transfer record. Step-specific
    /// prerequisites are checked without any chain read: approval is only for
    /// an EVM source, burn requires a completed or skipped prerequisite
    /// approval on an EVM source, receive requires a confirmed burn with
    /// verified facts and a message identity, and unknown or completed steps
    /// are refused so no new burn or receive is created automatically.
    pub fn new(
        record: BridgeTransferRecord,
        step: BridgeWriteStep,
        step_account: ChainAccountAddress,
        mode: BridgeRequestMode,
        authority: BridgeExecutionAuthority,
    ) -> Result<Self, BridgeError> {
        let route = record.route();
        let chain = step_chain(route, step);
        if step_account.chain() != chain {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Precheck,
                false,
                "use a step payer account on the step chain",
            ));
        }
        if matches!(step, BridgeWriteStep::Approve | BridgeWriteStep::Burn)
            && &step_account != record.payer()
        {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Precheck,
                false,
                "source-chain approve and burn steps must use the transfer payer account",
            ));
        }
        let status = record.status();
        if matches!(
            status,
            BridgeTransferStatus::Completed | BridgeTransferStatus::ManualIntervention
        ) {
            return Err(bridge_error(
                BridgeErrorCode::ExecutionDisabled,
                BridgeStage::Execute,
                false,
                "the transfer is already terminal; query status or start a new transfer",
            ));
        }
        match step {
            BridgeWriteStep::Approve => {
                if route.source().evm_chain_id().is_none() {
                    return Err(bridge_error(
                        BridgeErrorCode::UnsupportedRoute,
                        BridgeStage::Approve,
                        false,
                        "skip approval on a non-EVM source route",
                    ));
                }
                if !matches!(
                    record.approve().state(),
                    BridgeStepState::NotStarted
                        | BridgeStepState::Simulated
                        | BridgeStepState::Failed
                        | BridgeStepState::Rejected
                ) {
                    return Err(bridge_error(
                        BridgeErrorCode::ExecutionDisabled,
                        BridgeStage::Approve,
                        false,
                        "the approval step is already complete or unknown; query status",
                    ));
                }
            }
            BridgeWriteStep::Burn => {
                if !matches!(
                    record.burn().state(),
                    BridgeStepState::NotStarted
                        | BridgeStepState::Simulated
                        | BridgeStepState::Failed
                        | BridgeStepState::Rejected
                ) {
                    return Err(bridge_error(
                        BridgeErrorCode::SubmitUnknown,
                        BridgeStage::Burn,
                        false,
                        "the burn step is already confirmed or unknown; never automatically re-burn",
                    ));
                }
                if matches!(
                    status,
                    BridgeTransferStatus::BurnUnknown
                        | BridgeTransferStatus::SubmitUnknown
                        | BridgeTransferStatus::AttestationPending
                        | BridgeTransferStatus::AttestationExpired
                        | BridgeTransferStatus::AttestationReady
                        | BridgeTransferStatus::ReceiveSimulated
                        | BridgeTransferStatus::ReceiveConfirmed
                        | BridgeTransferStatus::ReceiveFailed
                        | BridgeTransferStatus::ReceiveUnknown
                ) {
                    return Err(bridge_error(
                        BridgeErrorCode::SubmitUnknown,
                        BridgeStage::Burn,
                        false,
                        "query the existing transfer status; never automatically re-burn",
                    ));
                }
                if route.source().evm_chain_id().is_some()
                    && !matches!(
                        record.approve().state(),
                        BridgeStepState::Confirmed | BridgeStepState::Skipped
                    )
                {
                    return Err(bridge_error(
                        BridgeErrorCode::ApprovalRequired,
                        BridgeStage::Burn,
                        false,
                        "confirm or skip the source approval before burning",
                    ));
                }
            }
            BridgeWriteStep::Receive => {
                if record.burn().state() != BridgeStepState::Confirmed {
                    return Err(bridge_error(
                        BridgeErrorCode::DestinationProofMissing,
                        BridgeStage::Receive,
                        false,
                        "receive requires a confirmed source burn",
                    ));
                }
                if effective_message_id(&record).is_none() || record.verified().is_none() {
                    return Err(bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Receive,
                        false,
                        "receive requires verified facts and the exact message identity",
                    ));
                }
                if !matches!(
                    record.receive().state(),
                    BridgeStepState::NotStarted
                        | BridgeStepState::Simulated
                        | BridgeStepState::Failed
                        | BridgeStepState::Rejected
                ) {
                    return Err(bridge_error(
                        BridgeErrorCode::SubmitUnknown,
                        BridgeStage::Receive,
                        false,
                        "the receive step is already confirmed or unknown; query status before any resend",
                    ));
                }
            }
        }
        Ok(Self {
            record,
            step,
            step_account,
            mode,
            authority,
            simulation: bridge_step_simulation_flow::State::Requested,
            execution: bridge_step_execution_flow::State::Execute,
            preview: None,
            preview_record: None,
            usable_digest: None,
            preview_stored: false,
            loaded_issued_at: None,
            loaded_expires_at: None,
            expected_message_id: None,
            requested_digest: None,
            pending_tx: None,
            claimed_digest: None,
            consumed_digests: BTreeSet::new(),
            last_clock: None,
            last_error: None,
            contract_errors: Vec::new(),
            terminated: false,
        })
    }

    pub fn record(&self) -> &BridgeTransferRecord {
        &self.record
    }

    pub fn step_kind(&self) -> BridgeWriteStep {
        self.step
    }

    /// Step digest recorded on the current step record.
    pub fn step_digest(&self) -> Option<BridgeDigest> {
        self.current_step_record().step_digest()
    }

    pub fn step_account(&self) -> &ChainAccountAddress {
        &self.step_account
    }

    pub fn request_mode(&self) -> BridgeRequestMode {
        self.mode
    }

    pub fn status(&self) -> BridgeTransferStatus {
        self.record.status()
    }

    pub fn next_step(&self) -> BridgeNextStep {
        self.record.next_step()
    }

    fn effective_message_id(&self) -> Option<MessageId> {
        effective_message_id(&self.record)
    }

    pub fn simulation_state(&self) -> bridge_step_simulation_flow::State {
        self.simulation
    }

    pub fn execution_state(&self) -> bridge_step_execution_flow::State {
        self.execution
    }

    pub fn preview(&self) -> Option<&BridgeStepPreview> {
        self.preview.as_ref()
    }

    pub fn preview_record(&self) -> Option<&BridgePreviewRecord> {
        self.preview_record.as_ref()
    }

    /// A usable digest exists only after a successful simulation whose preview
    /// was stored, or after an execute path loaded and validated the saved
    /// preview. Before that point execution is fail-closed.
    pub fn usable_digest(&self) -> Option<BridgeDigest> {
        self.usable_digest
    }

    pub fn last_error(&self) -> Option<&BridgeError> {
        self.last_error.as_ref()
    }

    pub fn contract_errors(&self) -> &[BridgeError] {
        &self.contract_errors
    }

    /// Inclusive measured-fee check against the record fee bound.
    pub fn check_fee_bound(&self, measured: UsdcFee) -> Result<(), BridgeError> {
        check_measured_fee(self.record.fee_bound(), measured)
    }

    fn record_contract_error(&mut self) -> BridgeError {
        let error = contract_violation();
        self.contract_errors.push(error.clone());
        self.last_error = Some(error.clone());
        error
    }

    fn ensure_active(&mut self) -> Result<(), BridgeError> {
        if self.terminated {
            return Err(self.record_contract_error());
        }
        Ok(())
    }

    fn advance_simulation(
        &mut self,
        event: bridge_step_simulation_flow::Event,
    ) -> Result<(), BridgeError> {
        let Some(next) = self.simulation.step(event) else {
            return Err(self.record_contract_error());
        };
        if next == self.simulation {
            return Err(self.record_contract_error());
        }
        self.simulation = next;
        Ok(())
    }

    fn advance_execution(
        &mut self,
        event: bridge_step_execution_flow::Event,
    ) -> Result<(), BridgeError> {
        let Some(next) = self.execution.step(event) else {
            return Err(self.record_contract_error());
        };
        if next == self.execution && !valid_execution_self_transition(self.execution, event) {
            return Err(self.record_contract_error());
        }
        self.execution = next;
        Ok(())
    }

    fn expected_binding(
        &self,
        message_id: Option<MessageId>,
    ) -> Result<BridgeStepBinding, BridgeError> {
        StepDigestTask::new()
            .run(StepDigestInput::BindRecord {
                record: &self.record,
                step: self.step,
                step_account: &self.step_account,
                message_id,
            })
            .into_binding()
    }

    fn validate_message_binding(&self, message_id: Option<MessageId>) -> Result<(), BridgeError> {
        StepDigestTask::new()
            .run(StepDigestInput::CheckMessageBinding {
                step: self.step,
                message_id,
                recorded_message_id: self.record.message_id(),
                effective_message_id: self.effective_message_id(),
            })
            .into_verified()
    }

    /// Binding for the current record, account and step chain. The signer slot
    /// and scheme are derived from the step chain and cannot be substituted.
    pub fn preview_binding(
        &self,
        message_id: Option<MessageId>,
    ) -> Result<BridgeStepBinding, BridgeError> {
        self.validate_message_binding(message_id)?;
        self.expected_binding(message_id)
    }

    /// Build a canonical step preview with the fixed 300000 ms window. This is
    /// a pure preview construction and never marks the digest usable.
    pub fn build_preview(
        &self,
        message_id: Option<MessageId>,
        nonce: &str,
        issued_at: Timestamp,
    ) -> Result<BridgeStepPreview, BridgeError> {
        let binding = self.preview_binding(message_id)?;
        StepDigestTask::new()
            .run(StepDigestInput::BuildPreview {
                binding,
                nonce: nonce.to_string(),
                issued_at,
                expires_at: None,
            })
            .into_preview()
    }

    /// Attach one public, secret-free last-known fact (for example the
    /// ephemeral event account public key or frozen signed bytes digest) to
    /// the durable record without advancing the execution state machine.
    pub fn attach_last_known_fact(
        &mut self,
        key: &str,
        value: &str,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        self.ensure_active()?;
        if now.as_millis() <= 0 {
            return Err(contract_violation());
        }
        let fact = LastKnownFact::new(key, value, now).map_err(|_| contract_violation())?;
        let mut facts = self.record.last_known().to_vec();
        if let Some(existing) = facts.iter_mut().find(|entry| entry.key() == fact.key()) {
            *existing = fact;
        } else {
            facts.push(fact);
        }
        let record = BridgeTransferRecord::new(
            self.record.transfer_id().clone(),
            self.record.route(),
            self.record.source_request_id().clone(),
            self.record.payer().clone(),
            self.record.recipient().clone(),
            self.record.amount(),
            self.record.mode(),
            self.record.fee_bound(),
            self.record.status(),
            self.record.next_step(),
            self.record.burn_tx().cloned(),
            self.record.message_id(),
            self.record.verified().cloned(),
            self.record.approve().clone(),
            self.record.burn().clone(),
            self.record.receive().clone(),
            facts,
            now,
        )
        .map_err(|_| contract_violation())?;
        self.record = record;
        Ok(())
    }

    fn step_parts(&self) -> (BridgeStepRecord, BridgeStepRecord, BridgeStepRecord) {
        (
            self.record.approve().clone(),
            self.record.burn().clone(),
            self.record.receive().clone(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn rebuild_record(
        &mut self,
        status: BridgeTransferStatus,
        next_step: BridgeNextStep,
        approve: BridgeStepRecord,
        burn: BridgeStepRecord,
        receive: BridgeStepRecord,
        burn_tx: Option<BridgeTransactionIdentity>,
        message_id: Option<MessageId>,
        verified: Option<VerifiedTransferFacts>,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        let updated_at = if now.as_millis() > 0 {
            now
        } else {
            return Err(contract_violation());
        };
        let record = BridgeTransferRecord::new(
            self.record.transfer_id().clone(),
            self.record.route(),
            self.record.source_request_id().clone(),
            self.record.payer().clone(),
            self.record.recipient().clone(),
            self.record.amount(),
            self.record.mode(),
            self.record.fee_bound(),
            status,
            next_step,
            burn_tx,
            message_id,
            verified,
            approve,
            burn,
            receive,
            self.record.last_known().to_vec(),
            updated_at,
        )
        .map_err(|_| contract_violation())?;
        self.record = record;
        Ok(())
    }

    fn current_step_record(&self) -> BridgeStepRecord {
        match self.step {
            BridgeWriteStep::Approve => self.record.approve().clone(),
            BridgeWriteStep::Burn => self.record.burn().clone(),
            BridgeWriteStep::Receive => self.record.receive().clone(),
        }
    }

    fn build_step_record(
        &self,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        digest: Option<BridgeDigest>,
    ) -> Result<BridgeStepRecord, BridgeError> {
        let current = self.current_step_record();
        let pointer = current.current_preview_digest().or(digest);
        BridgeStepRecord::with_pointer(
            self.step,
            state,
            tx,
            pointer,
            current.preview_revision(),
            current.record_revision(),
            current.preview_history().to_vec(),
        )
        .map_err(|_| contract_violation())
    }

    fn update_step_record(
        &mut self,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        digest: Option<BridgeDigest>,
        status: BridgeTransferStatus,
        next_step: BridgeNextStep,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        let step_record = self.build_step_record(state, tx, digest)?;
        let (mut approve, mut burn, mut receive) = self.step_parts();
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        self.rebuild_record(
            status,
            next_step,
            approve,
            burn,
            receive,
            self.record.burn_tx().cloned(),
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )
    }

    fn update_simulated_pointer(
        &mut self,
        digest: BridgeDigest,
        status: BridgeTransferStatus,
        next_step: BridgeNextStep,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        let current = self.current_step_record();
        let mut history = current.preview_history().to_vec();
        let same_pointer = current.current_preview_digest() == Some(digest);
        if let Some(old) = current.current_preview_digest()
            && old != digest
            && !history.iter().any(|reference| reference.digest() == old)
        {
            history.push(BridgePreviewReference::new(old, current.preview_revision()));
        }
        let step_record = BridgeStepRecord::with_pointer(
            self.step,
            BridgeStepState::Simulated,
            None,
            Some(digest),
            if same_pointer {
                current.preview_revision()
            } else {
                Revision::INITIAL
            },
            current.record_revision(),
            history,
        )
        .map_err(|_| contract_violation())?;
        let (mut approve, mut burn, mut receive) = self.step_parts();
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        self.rebuild_record(
            status,
            next_step,
            approve,
            burn,
            receive,
            self.record.burn_tx().cloned(),
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )
    }

    fn advance_preview_revision(
        &mut self,
        revision: Revision,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        let current = self.current_step_record();
        let step_record = BridgeStepRecord::with_pointer(
            self.step,
            current.state(),
            current.tx().cloned(),
            current.current_preview_digest(),
            revision,
            current.record_revision(),
            current.preview_history().to_vec(),
        )
        .map_err(|_| contract_violation())?;
        let (mut approve, mut burn, mut receive) = self.step_parts();
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        self.rebuild_record(
            self.record.status(),
            self.record.next_step(),
            approve,
            burn,
            receive,
            self.record.burn_tx().cloned(),
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )
    }

    fn previous_clock(&self, now: Timestamp) -> Result<Option<Timestamp>, BridgeError> {
        if now.as_millis() <= 0 {
            return Err(contract_violation());
        }
        Ok(self.last_clock)
    }

    fn set_clock(&mut self, now: Timestamp) {
        self.last_clock = Some(match self.last_clock {
            Some(last) if last.as_millis() > now.as_millis() => last,
            _ => now,
        });
    }

    fn window_event(
        &self,
        issued_at: Timestamp,
        now: Timestamp,
    ) -> bridge_step_execution_flow::Event {
        match StepDigestTask::new().run(StepDigestInput::ClassifyPreviewWindow {
            issued_at,
            now,
            last_observed: self.last_clock,
        }) {
            StepDigestOutcome::ClockRegressed => bridge_step_execution_flow::Event::ClockRegressed,
            StepDigestOutcome::Expired => bridge_step_execution_flow::Event::PreviewExpired,
            _ => bridge_step_execution_flow::Event::PreviewExpired,
        }
    }

    fn check_window(
        &mut self,
        issued_at: Timestamp,
        expires_at: Timestamp,
        now: Timestamp,
    ) -> Result<(), BridgeError> {
        let previous = self.previous_clock(now)?;
        StepDigestTask::new()
            .run(StepDigestInput::ValidatePreviewWindow {
                issued_at,
                expires_at,
                now,
                last_observed: previous,
            })
            .into_verified()?;
        self.set_clock(now);
        Ok(())
    }

    fn finish(&mut self, parts: ReportParts) -> Result<BridgeTaskStep, BridgeError> {
        if self.terminated {
            return Err(self.record_contract_error());
        }
        if parts.observed_at.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if let Some(error) = &parts.error {
            self.last_error = Some(error.clone());
        }
        let mut missing_reasons = Vec::new();
        let mut push = |field: &str, reason: &str| -> Result<(), BridgeError> {
            missing_reasons
                .push(BridgeFieldReason::new(field, reason).map_err(|_| contract_violation())?);
            Ok(())
        };
        push("quote", "quote is not retained by the write-step task")?;
        if parts.source_tx.is_none() {
            push("sourceTx", "no source transaction identity in this outcome")?;
        }
        if parts.destination_tx.is_none() {
            push(
                "destinationTx",
                "no destination transaction identity in this outcome",
            )?;
        }
        if parts.message_id.is_none() {
            push(
                "messageId",
                "no message identity is available for this step",
            )?;
        }
        push(
            "attestation",
            "attestation facts are queried through the attestation status task",
        )?;
        if parts.confirmation_digest.is_none() {
            push(
                "confirmationDigest",
                "no usable preview digest is available for this outcome",
            )?;
        }
        if parts.expires_at.is_none() {
            push(
                "expiresAt",
                "no usable preview expiry is available for this outcome",
            )?;
        }
        let report = BridgeReport::new(
            command_for_step(self.step),
            parts.step_result,
            parts.submitted,
            parts.status,
            Some(self.record.transfer_id().clone()),
            Some(self.record.route()),
            Some(self.record.mode()),
            Some(self.record.amount()),
            None,
            parts.source_tx,
            parts.destination_tx,
            parts.message_id,
            None,
            parts.confirmation_digest,
            parts.expires_at,
            Some(parts.next_step),
            parts.error,
            parts.warnings,
            missing_reasons,
            parts.observed_at,
        )
        .map_err(|_| self.record_contract_error())?;
        self.terminated = true;
        Ok(BridgeTaskStep::Terminal(report))
    }

    /// Begin simulating this single write step. The default mode is
    /// simulate-only; execute requests must use `start_execution` with an
    /// explicit confirmation digest.
    pub fn start_simulation(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if !matches!(self.mode, BridgeRequestMode::Simulate) {
            return Err(self.record_contract_error());
        }
        if self.simulation != bridge_step_simulation_flow::State::Requested {
            return Err(self.record_contract_error());
        }
        if matches!(
            self.record.status(),
            BridgeTransferStatus::BurnUnknown
                | BridgeTransferStatus::ReceiveUnknown
                | BridgeTransferStatus::SubmitUnknown
                | BridgeTransferStatus::Completed
                | BridgeTransferStatus::ManualIntervention
        ) {
            self.advance_simulation(bridge_step_simulation_flow::Event::PrerequisiteMissing)?;
            let (status, next_step) = simulated_status(self.step);
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::Refused,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(bridge_error(
                    BridgeErrorCode::SubmitUnknown,
                    BridgeStage::Simulate,
                    false,
                    "query the existing transfer status; never automatically re-burn or resend",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.set_clock(now);
        self.advance_simulation(bridge_step_simulation_flow::Event::BeginSimulation)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::SimulateStep { step: self.step },
        ))
    }

    /// Apply the typed simulation answer. The receipt must bind the exact step
    /// digest and message identity. Only a successful simulation with a valid
    /// preview requests preview storage; no digest is usable until that store
    /// succeeds.
    pub fn simulation_ready(
        &mut self,
        preview: BridgeStepPreview,
        receipt: BridgeSimulationReceipt,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.simulation != bridge_step_simulation_flow::State::Simulating {
            return Err(self.record_contract_error());
        }
        let expected = self.expected_binding(preview.binding().message_id())?;
        if preview.binding() != &expected {
            self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
            return self.finish(ReportParts {
                status: simulated_status(self.step).0,
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: simulated_status(self.step).1,
                error: Some(bridge_error(
                    BridgeErrorCode::ConfirmationDigestMismatch,
                    BridgeStage::Confirm,
                    false,
                    "the preview does not bind the current transfer fields; re-simulate",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if let Err(error) = self.validate_message_binding(preview.binding().message_id()) {
            self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
            let (status, next_step) = simulated_status(self.step);
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(error),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if let Err(error) = verify_preview_time(self, &preview, now) {
            self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
            let (status, next_step) = simulated_status(self.step);
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(error),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if receipt.step() != self.step
            || receipt.step_digest() != preview.digest()
            || receipt.message_id() != preview.binding().message_id()
        {
            self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
            let (status, next_step) = simulated_status(self.step);
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(bridge_error(
                    BridgeErrorCode::ConfirmationDigestMismatch,
                    BridgeStage::Simulate,
                    false,
                    "simulation receipt does not bind the exact step digest, step and message identity; re-simulate",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if receipt.result().kind() != SimulationResultKind::Succeeded {
            self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
            let (status, next_step) = failed_status(self.step);
            self.update_step_record(BridgeStepState::Failed, None, None, status, next_step, now)?;
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::SimulationFailed,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(bridge_error(
                    BridgeErrorCode::SimulationFailed,
                    BridgeStage::Simulate,
                    false,
                    "fix the reported simulation failure before requesting a new preview",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.set_clock(now);
        self.advance_simulation(bridge_step_simulation_flow::Event::SimulationPassed)?;
        let (status, next_step) = simulated_status(self.step);
        self.update_simulated_pointer(preview.digest(), status, next_step, now)?;
        let record = StepDigestTask::new()
            .run(StepDigestInput::RecordPreview {
                preview: &preview,
                revision: Revision::INITIAL,
                state: BridgePreviewState::Available,
            })
            .into_record()?;
        self.preview_record = Some(record.clone());
        self.preview = Some(preview);
        self.usable_digest = None;
        self.preview_stored = false;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::StorePreview { record },
        ))
    }

    /// Typed simulation failure before any preview is stored. No digest is
    /// usable and no later signer/broadcast requirement can be produced.
    pub fn simulation_failed(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.simulation != bridge_step_simulation_flow::State::Simulating {
            return Err(self.record_contract_error());
        }
        self.advance_simulation(bridge_step_simulation_flow::Event::SimulationReverted)?;
        let (status, next_step) = failed_status(self.step);
        self.update_step_record(BridgeStepState::Failed, None, None, status, next_step, now)?;
        self.usable_digest = None;
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::SimulationFailed,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Confirm that the one-step preview was persisted successfully. Only now
    /// does the session expose a usable confirmation digest.
    pub fn preview_stored(
        &mut self,
        stored: BridgePreviewRecord,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.simulation != bridge_step_simulation_flow::State::Simulated || self.preview_stored {
            return Err(self.record_contract_error());
        }
        let Some(preview) = self.preview.clone() else {
            return Err(self.record_contract_error());
        };
        if *stored.state() != BridgePreviewState::Available {
            let error = bridge_error(
                BridgeErrorCode::PreviewUnavailable,
                BridgeStage::Store,
                false,
                "stored preview does not match the simulated step; re-simulate",
            );
            return self.contract_error_with_finish(error, now);
        }
        if let Err(error) = StepDigestTask::new()
            .run(StepDigestInput::VerifyStoredPreview {
                record: &stored,
                expected: preview.binding(),
                expected_digest: preview.digest(),
                expected_payload: preview.canonical_payload(),
            })
            .into_verified()
        {
            return self.contract_error_with_finish(error, now);
        }
        if let Err(error) = verify_preview_time(self, &preview, now) {
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: preview.binding().message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(error),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.set_clock(now);
        self.preview_stored = true;
        self.usable_digest = Some(preview.digest());
        self.preview_record = Some(stored);
        let (status, next_step) = simulated_status(self.step);
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Simulated,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: preview.binding().message_id(),
            confirmation_digest: Some(preview.digest()),
            expires_at: Some(preview.expires_at()),
            next_step,
            error: None,
            warnings: vec![
                "public RPC can see address and transaction intent before simulation".to_string(),
            ],
            observed_at: now,
        })
    }

    /// Preview storage failed or was unavailable. This is fail-closed: the
    /// report carries no usable digest and execution stays disabled.
    pub fn preview_store_unavailable(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.simulation != bridge_step_simulation_flow::State::Simulated || self.preview_stored {
            return Err(self.record_contract_error());
        }
        self.usable_digest = None;
        let (status, next_step) = simulated_status(self.step);
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Simulated,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .preview
                .as_ref()
                .and_then(|preview| preview.binding().message_id())
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: vec![
                "preview was not stored; no usable digest and execution is disabled".to_string(),
            ],
            observed_at: now,
        })
    }

    fn contract_error_with_finish(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        let (status, next_step) = simulated_status(self.step);
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::NeedsPreview,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Begin executing one write step after explicit confirmation. Missing
    /// authorization, a missing or mismatched digest, an unknown or completed
    /// step all fail closed with a terminal refusal and no signer/broadcast
    /// requirement.
    pub fn start_execution(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        let BridgeRequestMode::Execute(digest) = self.mode else {
            return Err(self.record_contract_error());
        };
        if self.execution != bridge_step_execution_flow::State::Execute {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        if self.authority != BridgeExecutionAuthority::ExplicitlyAuthorized {
            self.advance_execution(bridge_step_execution_flow::Event::PrerequisiteMissing)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::Refused,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Confirm,
                    false,
                    "supply explicit execution authorization for this step",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        let recorded_digest = match self.step {
            BridgeWriteStep::Approve => self.record.approve().step_digest(),
            BridgeWriteStep::Burn => self.record.burn().step_digest(),
            BridgeWriteStep::Receive => self.record.receive().step_digest(),
        };
        let step_state = match self.step {
            BridgeWriteStep::Approve => self.record.approve().state(),
            BridgeWriteStep::Burn => self.record.burn().state(),
            BridgeWriteStep::Receive => self.record.receive().state(),
        };
        if matches!(
            self.record.status(),
            BridgeTransferStatus::BurnUnknown
                | BridgeTransferStatus::ReceiveUnknown
                | BridgeTransferStatus::SubmitUnknown
                | BridgeTransferStatus::Completed
                | BridgeTransferStatus::ManualIntervention
        ) || step_state == BridgeStepState::SubmitUnknown
            || step_state == BridgeStepState::Confirmed
        {
            self.advance_execution(bridge_step_execution_flow::Event::PrerequisiteMissing)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::Refused,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Execute,
                    false,
                    "query the existing step status; never automatically re-run or re-burn",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if step_state != BridgeStepState::Simulated || recorded_digest != Some(digest) {
            self.advance_execution(bridge_step_execution_flow::Event::PrerequisiteMissing)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::Refused,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Execute,
                    false,
                    "no stored preview digest matches this step; simulate and store a preview first",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.requested_digest = Some(digest);
        self.advance_execution(bridge_step_execution_flow::Event::StartPreviewLoad)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::LoadPreview { digest },
        ))
    }

    /// Reject a preview load when the durable preview record could not be
    /// read. No synthetic preview record is fabricated; the execution flow
    /// refuses with the digest owner's malformed-preview answer.
    pub fn preview_load_failed(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::LoadPreview
            || self.requested_digest.is_none()
        {
            return Err(self.record_contract_error());
        }
        let _ = self.previous_clock(now)?;
        let error = StepDigestTask::new()
            .run(StepDigestInput::PreviewLoadUnavailable)
            .into_verified()
            .expect_err("preview load failure is always refused");
        self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
        self.finish(ReportParts {
            status: self.record.status(),
            step_result: BridgeStepResult::NeedsPreview,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step: self.record.next_step(),
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Load the original single-step preview record and validate its digest,
    /// payload, state, exact field binding and 300-second window. Any field
    /// change relative to the stored payload invalidates the old confirmation.
    pub fn load_preview(
        &mut self,
        record: BridgePreviewRecord,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::LoadPreview {
            return Err(self.record_contract_error());
        }
        let Some(requested_digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        let previous = self.previous_clock(now)?;
        if record.step() != self.step
            || record.transfer_id() != self.record.transfer_id()
            || record.digest() != requested_digest
        {
            self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::ConfirmationDigestMismatch,
                    BridgeStage::Confirm,
                    false,
                    "preview record does not match the requested step and digest; re-simulate",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if *record.state() != BridgePreviewState::Available
            || self.consumed_digests.contains(&record.digest())
        {
            self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self.effective_message_id(),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::PreviewConsumed,
                    BridgeStage::Confirm,
                    false,
                    "each preview can be claimed once; re-simulate for a fresh digest",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        let message_id = match self.step {
            BridgeWriteStep::Approve => None,
            BridgeWriteStep::Burn => record.message_id(),
            BridgeWriteStep::Receive => {
                let Some(recorded) = self.effective_message_id() else {
                    return Err(self.record_contract_error());
                };
                if record.message_id() != Some(recorded) {
                    self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
                    return self.finish(ReportParts {
                        status: self.record.status(),
                        step_result: BridgeStepResult::NeedsPreview,
                        submitted: SubmittedState::False,
                        source_tx: None,
                        destination_tx: None,
                        message_id: Some(recorded),
                        confirmation_digest: None,
                        expires_at: None,
                        next_step: self.record.next_step(),
                        error: Some(bridge_error(
                            BridgeErrorCode::MessageMismatch,
                            BridgeStage::Confirm,
                            false,
                            "preview message identity differs from the effective recorded message; re-simulate",
                        )),
                        warnings: Vec::new(),
                        observed_at: now,
                    });
                }
                Some(recorded)
            }
        };
        let expected = match self.expected_binding(message_id) {
            Ok(binding) => binding,
            Err(error) => {
                self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
                return self.finish(ReportParts {
                    status: self.record.status(),
                    step_result: BridgeStepResult::NeedsPreview,
                    submitted: SubmittedState::False,
                    source_tx: None,
                    destination_tx: None,
                    message_id,
                    confirmation_digest: None,
                    expires_at: None,
                    next_step: self.record.next_step(),
                    error: Some(error),
                    warnings: Vec::new(),
                    observed_at: now,
                });
            }
        };
        if let Err(error) = StepDigestTask::new()
            .run(StepDigestInput::VerifyPreview {
                record: &record,
                expected: &expected,
            })
            .into_verified()
        {
            let event = if error.code() == BridgeErrorCode::ConfirmationExpired {
                bridge_step_execution_flow::Event::PreviewExpired
            } else {
                bridge_step_execution_flow::Event::PreviewRejected
            };
            self.advance_execution(event)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id,
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(error),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if let Err(error) = StepDigestTask::new()
            .run(StepDigestInput::ValidatePreviewWindow {
                issued_at: record.issued_at(),
                expires_at: record.expires_at(),
                now,
                last_observed: previous,
            })
            .into_verified()
        {
            let event = if error.code() == BridgeErrorCode::ConfirmationExpired {
                self.window_event(record.issued_at(), now)
            } else {
                bridge_step_execution_flow::Event::PreviewRejected
            };
            self.advance_execution(event)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id,
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(error),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.set_clock(now);
        self.loaded_issued_at = Some(record.issued_at());
        self.loaded_expires_at = Some(record.expires_at());
        self.expected_message_id = message_id;
        self.usable_digest = Some(record.digest());
        self.preview_record = Some(record);
        self.advance_execution(bridge_step_execution_flow::Event::PreviewLoaded)?;
        self.advance_execution(bridge_step_execution_flow::Event::PreviewValid)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::ResimulateStep {
                step: self.step,
                digest: requested_digest,
            },
        ))
    }

    fn check_loaded_window(&mut self, now: Timestamp) -> Result<(), BridgeError> {
        let issued = self.loaded_issued_at.ok_or_else(contract_violation)?;
        let expires = self.loaded_expires_at.ok_or_else(contract_violation)?;
        self.check_window(issued, expires, now)
    }

    fn fail_window(
        &mut self,
        now: Timestamp,
        error: BridgeError,
    ) -> Result<BridgeTaskStep, BridgeError> {
        let issued = self
            .loaded_issued_at
            .unwrap_or_else(|| Timestamp::from_millis(1));
        let event = self.window_event(issued, now);
        self.advance_execution(event)?;
        self.finish(ReportParts {
            status: self.record.status(),
            step_result: BridgeStepResult::NeedsPreview,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step: self.record.next_step(),
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Apply the typed re-simulation answer before signing. It must bind the
    /// same step digest, message identity and succeeded outcome.
    pub fn resimulation_ready(
        &mut self,
        receipt: BridgeSimulationReceipt,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Resimulate {
            return Err(self.record_contract_error());
        }
        if let Err(error) = self.check_loaded_window(now) {
            return self.fail_window(now, error);
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        if receipt.step() != self.step
            || receipt.step_digest() != digest
            || receipt.message_id() != self.expected_message_id
        {
            self.advance_execution(bridge_step_execution_flow::Event::PreviewRejected)?;
            return self.finish(ReportParts {
                status: self.record.status(),
                step_result: BridgeStepResult::NeedsPreview,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self
                    .expected_message_id
                    .or_else(|| self.effective_message_id()),
                confirmation_digest: None,
                expires_at: None,
                next_step: self.record.next_step(),
                error: Some(bridge_error(
                    BridgeErrorCode::ConfirmationDigestMismatch,
                    BridgeStage::Simulate,
                    false,
                    "re-simulation no longer matches the confirmed step; re-simulate and reconfirm",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        if receipt.result().kind() != SimulationResultKind::Succeeded {
            self.advance_execution(bridge_step_execution_flow::Event::ResimulationFailed)?;
            let (status, next_step) = failed_status(self.step);
            self.update_step_record(
                BridgeStepState::Failed,
                None,
                Some(digest),
                status,
                next_step,
                now,
            )?;
            return self.finish(ReportParts {
                status,
                step_result: BridgeStepResult::SimulationFailed,
                submitted: SubmittedState::False,
                source_tx: None,
                destination_tx: None,
                message_id: self
                    .expected_message_id
                    .or_else(|| self.effective_message_id()),
                confirmation_digest: None,
                expires_at: None,
                next_step,
                error: Some(bridge_error(
                    BridgeErrorCode::SimulationFailed,
                    BridgeStage::Simulate,
                    false,
                    "re-simulation failed; do not sign and re-simulate after changes",
                )),
                warnings: Vec::new(),
                observed_at: now,
            });
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::ResimulationPassed)?;
        let chain = step_chain(self.record.route(), self.step);
        let (slot, scheme) = slot_and_scheme(chain);
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::CheckSignerIdentity {
                chain,
                slot,
                scheme,
            },
        ))
    }

    /// Record successful signer identity verification, then request the single
    /// preview claim before any signing.
    pub fn identity_verified(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::ReadyToSign {
            return Err(self.record_contract_error());
        }
        if let Err(error) = self.check_loaded_window(now) {
            return self.fail_window(now, error);
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        let Some(revision) = self
            .preview_record
            .as_ref()
            .map(BridgePreviewRecord::revision)
        else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(bridge_step_execution_flow::Event::IdentityVerified)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::ClaimPreview {
                digest,
                expected_revision: revision,
            },
        ))
    }

    /// Reject a signer identity mismatch before claim, sign or broadcast.
    pub fn identity_mismatch(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::ReadyToSign {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::IdentityMismatch)?;
        let digest = self.requested_digest;
        self.update_step_record(
            BridgeStepState::Rejected,
            None,
            digest,
            BridgeTransferStatus::Failed,
            BridgeNextStep::FixInput,
            now,
        )?;
        self.finish(ReportParts {
            status: BridgeTransferStatus::Failed,
            step_result: BridgeStepResult::Rejected,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step: BridgeNextStep::FixInput,
            error: Some(bridge_error(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Sign,
                false,
                "stop and verify the signer slot, chain and public identity before retrying",
            )),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Apply the typed single-use preview claim answer from the store. The
    /// store owns the locked claim decision; the task validates the returned
    /// claimed record and original window, advances the durable step
    /// lifecycle revision, and converges every refused answer to
    /// `needs_preview` without signing.
    pub fn claim_preview(
        &mut self,
        answer: ClaimStepPreviewAnswer,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::IdentityChecked {
            return Err(self.record_contract_error());
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        match answer {
            ClaimStepPreviewAnswer::Claimed(record) => {
                let previous_revision = self
                    .preview_record
                    .as_ref()
                    .map(BridgePreviewRecord::revision);
                let valid = record.digest() == digest
                    && matches!(
                        record.state(),
                        BridgePreviewState::Claimed { claimed_at } if *claimed_at == now
                    )
                    && previous_revision.is_some_and(|revision| record.revision() > revision)
                    && !self.consumed_digests.contains(&digest)
                    && self.claimed_digest != Some(digest);
                if !valid {
                    return self.reject_claim(
                        bridge_error(
                            BridgeErrorCode::PreviewConsumed,
                            BridgeStage::Confirm,
                            false,
                            "the preview was already claimed; re-simulate for a fresh digest",
                        ),
                        now,
                    );
                }
                if let Err(error) = self.check_loaded_window(now) {
                    return self.reject_claim(error, now);
                }
                self.consumed_digests.insert(digest);
                self.claimed_digest = Some(digest);
                let next_preview_revision =
                    self.current_step_record().preview_revision().next();
                self.advance_preview_revision(next_preview_revision, now)?;
                self.advance_execution(bridge_step_execution_flow::Event::ClaimAcquired)?;
                let chain = step_chain(self.record.route(), self.step);
                let (slot, scheme) = slot_and_scheme(chain);
                Ok(BridgeTaskStep::NextTask(BridgeTaskRequirement::SignStep {
                    step: self.step,
                    digest,
                    chain,
                    slot,
                    scheme,
                }))
            }
            ClaimStepPreviewAnswer::AlreadyClaimed
            | ClaimStepPreviewAnswer::RevisionConflict
            | ClaimStepPreviewAnswer::IllegalTransition => self.reject_claim(
                bridge_error(
                    BridgeErrorCode::PreviewConsumed,
                    BridgeStage::Confirm,
                    false,
                    "the preview was already claimed; re-simulate for a fresh digest",
                ),
                now,
            ),
            ClaimStepPreviewAnswer::ExpiredAtClaim => {
                let error = self
                    .check_loaded_window(now)
                    .err()
                    .unwrap_or_else(|| {
                        bridge_error(
                            BridgeErrorCode::ConfirmationExpired,
                            BridgeStage::Confirm,
                            false,
                            "the 300000 ms preview window expired; re-simulate and reconfirm",
                        )
                    });
                self.reject_claim(error, now)
            }
            ClaimStepPreviewAnswer::StalePointer | ClaimStepPreviewAnswer::PointerMismatch => {
                self.reject_claim(
                    bridge_error(
                        BridgeErrorCode::ConfirmationDigestMismatch,
                        BridgeStage::Confirm,
                        false,
                        "the confirmed preview no longer matches the record; re-simulate and confirm a fresh preview",
                    ),
                    now,
                )
            }
        }
    }

    fn reject_claim(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.advance_execution(bridge_step_execution_flow::Event::ClaimRejected)?;
        self.finish(ReportParts {
            status: self.record.status(),
            step_result: BridgeStepResult::NeedsPreview,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step: self.record.next_step(),
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Reject a signer refusal before any signature or broadcast exists.
    pub fn signer_rejected(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Claimed {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::SignerRejected)?;
        let digest = self.requested_digest;
        self.update_step_record(
            BridgeStepState::Rejected,
            None,
            digest,
            BridgeTransferStatus::Failed,
            BridgeNextStep::FixInput,
            now,
        )?;
        self.finish(ReportParts {
            status: BridgeTransferStatus::Failed,
            step_result: BridgeStepResult::Rejected,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step: BridgeNextStep::FixInput,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Record that the returned signature was locally verified against the
    /// frozen unsigned bytes and expected signer identity.
    pub fn signature_verified(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Claimed {
            return Err(self.record_contract_error());
        }
        if let Err(error) = self.check_loaded_window(now) {
            return self.fail_window(now, error);
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(bridge_step_execution_flow::Event::SignedVerified)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::PersistFrozenSignature {
                step: self.step,
                digest,
            },
        ))
    }

    /// Local signature verification failed: zero broadcast and no frozen
    /// transaction may be submitted.
    pub fn signature_invalid(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Claimed {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::SignatureInvalid)?;
        let digest = self.requested_digest;
        let (status, next_step) = failed_status(self.step);
        self.update_step_record(
            BridgeStepState::Failed,
            None,
            digest,
            status,
            next_step,
            now,
        )?;
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Failed,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(bridge_error(
                BridgeErrorCode::InvalidSignature,
                BridgeStage::Sign,
                false,
                "discard the invalid signature; zero broadcast and re-simulate before retrying",
            )),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Confirm that the local frozen signed bytes were persisted. The next
    /// requirement is the single frozen broadcast.
    pub fn frozen(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::SignedVerified {
            return Err(self.record_contract_error());
        }
        if let Err(error) = self.check_loaded_window(now) {
            return self.fail_window(now, error);
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(bridge_step_execution_flow::Event::Frozen)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::BroadcastFrozen {
                step: self.step,
                digest,
            },
        ))
    }

    /// Freezing the signed bytes failed before any broadcast; zero broadcast.
    pub fn frozen_failed(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::SignedVerified {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::FreezeFailed)?;
        let digest = self.requested_digest;
        let (status, next_step) = failed_status(self.step);
        self.update_step_record(
            BridgeStepState::Failed,
            None,
            digest,
            status,
            next_step,
            now,
        )?;
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Failed,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Record that the broadcast was accepted. The step is still pending until
    /// a status answer confirms or fails it; no bytes are rebuilt or re-signed.
    pub fn broadcast_accepted(
        &mut self,
        tx: BridgeTransactionIdentity,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if tx.chain() != step_chain(self.record.route(), self.step) {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::BroadcastAccepted)?;
        self.pending_tx = Some(tx.clone());
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::CheckStepStatus {
                step: self.step,
                tx,
            },
        ))
    }

    /// A definite broadcast rejection before acceptance. The step is failed
    /// and may only be re-simulated and re-confirmed explicitly.
    pub fn broadcast_rejected(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::BroadcastRejected)?;
        let digest = self.requested_digest;
        let (status, next_step) = failed_status(self.step);
        self.update_step_record(
            BridgeStepState::Rejected,
            None,
            digest,
            status,
            next_step,
            now,
        )?;
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Rejected,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Submission outcome is unknown. The local transaction identity and
    /// signature are retained, the step becomes `submit_unknown`, and any
    /// automatic re-burn or resend is forbidden.
    pub fn broadcast_ambiguous(
        &mut self,
        tx: BridgeTransactionIdentity,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if tx.chain() != step_chain(self.record.route(), self.step) {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::BroadcastAmbiguous)?;
        let digest = self.requested_digest;
        let (status, next_step) = unknown_status(self.step);
        let (mut approve, mut burn, mut receive) = self.step_parts();
        let step_record =
            self.build_step_record(BridgeStepState::SubmitUnknown, Some(tx.clone()), digest)?;
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        let burn_tx = if self.step == BridgeWriteStep::Burn {
            Some(tx.clone())
        } else {
            self.record.burn_tx().cloned()
        };
        self.rebuild_record(
            status,
            next_step,
            approve,
            burn,
            receive,
            burn_tx,
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )?;
        let (source_tx, destination_tx) = if self.step == BridgeWriteStep::Receive {
            (self.record.burn_tx().cloned(), Some(tx))
        } else {
            (Some(tx), None)
        };
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Unknown,
            submitted: SubmittedState::Unknown,
            source_tx,
            destination_tx,
            message_id: self.expected_message_id.or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(bridge_error(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Submit,
                true,
                "query the submitted transaction status first; never automatically re-burn or resend",
            )),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Confirm one step after a terminal status answer. Approve confirmation
    /// moves to burn; burn confirmation moves to attestation; receive
    /// confirmation completes the transfer with a destination transaction.
    pub fn status_confirmed(
        &mut self,
        tx: BridgeTransactionIdentity,
        message_id: Option<MessageId>,
        verified: Option<VerifiedTransferFacts>,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if tx.chain() != step_chain(self.record.route(), self.step) {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::StatusConfirmed)?;
        let digest = self.requested_digest;
        let (status, next_step) = confirmed_status(self.step);
        let (mut approve, mut burn, mut receive) = self.step_parts();
        let step_record =
            self.build_step_record(BridgeStepState::Confirmed, Some(tx.clone()), digest)?;
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        let mut burn_tx = self.record.burn_tx().cloned();
        let mut next_message_id = self.record.message_id();
        let mut next_verified = self.record.verified().cloned();
        match self.step {
            BridgeWriteStep::Approve => {
                self.rebuild_record(
                    status,
                    next_step,
                    approve,
                    burn,
                    receive,
                    burn_tx,
                    next_message_id,
                    next_verified,
                    now,
                )?;
            }
            BridgeWriteStep::Burn => {
                burn_tx = Some(tx.clone());
                next_message_id = message_id.or(next_message_id);
                next_verified = verified.or(next_verified);
                self.rebuild_record(
                    status,
                    next_step,
                    approve,
                    burn,
                    receive,
                    burn_tx.clone(),
                    next_message_id,
                    next_verified,
                    now,
                )?;
            }
            BridgeWriteStep::Receive => {
                self.rebuild_record(
                    status,
                    next_step,
                    approve,
                    burn,
                    receive,
                    burn_tx.clone(),
                    next_message_id,
                    next_verified,
                    now,
                )?;
            }
        }
        let (source_tx, destination_tx, step_result) = match self.step {
            BridgeWriteStep::Approve | BridgeWriteStep::Burn => (
                Some(tx),
                None,
                if self.step == BridgeWriteStep::Approve {
                    BridgeStepResult::Confirmed
                } else {
                    BridgeStepResult::Confirmed
                },
            ),
            BridgeWriteStep::Receive => (
                self.record.burn_tx().cloned(),
                Some(tx),
                BridgeStepResult::Completed,
            ),
        };
        self.finish(ReportParts {
            status,
            step_result,
            submitted: SubmittedState::True,
            source_tx,
            destination_tx,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: None,
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// A definite terminal status failure. A definite source failure may be
    /// re-simulated and re-confirmed explicitly; it never triggers automatic
    /// re-burn or resend.
    pub fn status_failed(
        &mut self,
        error: BridgeError,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::StatusFailed)?;
        let digest = self.requested_digest;
        let (status, next_step) = failed_status(self.step);
        let (mut approve, mut burn, mut receive) = self.step_parts();
        let step_record =
            self.build_step_record(BridgeStepState::Failed, self.pending_tx.clone(), digest)?;
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        self.rebuild_record(
            status,
            next_step,
            approve,
            burn,
            receive,
            self.record.burn_tx().cloned(),
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )?;
        let (source_tx, destination_tx) = if self.step == BridgeWriteStep::Receive {
            (self.record.burn_tx().cloned(), self.pending_tx.clone())
        } else {
            (self.pending_tx.clone(), None)
        };
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Failed,
            submitted: SubmittedState::True,
            source_tx,
            destination_tx,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(error),
            warnings: Vec::new(),
            observed_at: now,
        })
    }

    /// Status is still pending: keep waiting without re-signing or rebuilding.
    pub fn status_pending(
        &mut self,
        tx: BridgeTransactionIdentity,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::StatusPending)?;
        Ok(BridgeTaskStep::NextTask(
            BridgeTaskRequirement::CheckStepStatus {
                step: self.step,
                tx,
            },
        ))
    }

    /// Status is unknown after submission. Retain the local transaction
    /// identity, record `submit_unknown` and never automatically re-burn.
    pub fn status_unknown(
        &mut self,
        tx: BridgeTransactionIdentity,
        now: Timestamp,
    ) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        if now.as_millis() <= 0 {
            return Err(self.record_contract_error());
        }
        if tx.chain() != step_chain(self.record.route(), self.step) {
            return Err(self.record_contract_error());
        }
        self.set_clock(now);
        self.advance_execution(bridge_step_execution_flow::Event::StatusUnknown)?;
        let digest = self.requested_digest;
        let (status, next_step) = unknown_status(self.step);
        let (mut approve, mut burn, mut receive) = self.step_parts();
        let step_record =
            self.build_step_record(BridgeStepState::SubmitUnknown, Some(tx.clone()), digest)?;
        match self.step {
            BridgeWriteStep::Approve => approve = step_record,
            BridgeWriteStep::Burn => burn = step_record,
            BridgeWriteStep::Receive => receive = step_record,
        }
        let burn_tx = if self.step == BridgeWriteStep::Burn {
            Some(tx.clone())
        } else {
            self.record.burn_tx().cloned()
        };
        self.rebuild_record(
            status,
            next_step,
            approve,
            burn,
            receive,
            burn_tx,
            self.record.message_id(),
            self.record.verified().cloned(),
            now,
        )?;
        let (source_tx, destination_tx) = if self.step == BridgeWriteStep::Receive {
            (self.record.burn_tx().cloned(), Some(tx))
        } else {
            (Some(tx), None)
        };
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::Unknown,
            submitted: SubmittedState::Unknown,
            source_tx,
            destination_tx,
            message_id: self.effective_message_id(),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(bridge_error(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Submit,
                true,
                "query the submitted transaction status first; keep the local signature and never re-sign or re-burn",
            )),
            warnings: Vec::new(),
            observed_at: now,
        })
    }
    /// Report projection for an execute attempt with a stale digest that
    /// re-simulated a fresh preview without signing or broadcasting.
    pub fn reissued_preview_report(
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
        .map_err(|_| {
            bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Confirm,
                false,
                "fix the bridge request before retrying",
            )
        })
    }

    /// Typed re-simulation failure before any signature or broadcast: the
    /// receipt check is answered by this bridge-transfer step task without
    /// fabricating a Host-side failed receipt.
    pub fn resimulation_failed(&mut self, now: Timestamp) -> Result<BridgeTaskStep, BridgeError> {
        self.ensure_active()?;
        if self.execution != bridge_step_execution_flow::State::Resimulate {
            return Err(self.record_contract_error());
        }
        if let Err(error) = self.check_loaded_window(now) {
            return self.fail_window(now, error);
        }
        let Some(digest) = self.requested_digest else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(bridge_step_execution_flow::Event::ResimulationFailed)?;
        let (status, next_step) = failed_status(self.step);
        self.update_step_record(
            BridgeStepState::Failed,
            None,
            Some(digest),
            status,
            next_step,
            now,
        )?;
        self.finish(ReportParts {
            status,
            step_result: BridgeStepResult::SimulationFailed,
            submitted: SubmittedState::False,
            source_tx: None,
            destination_tx: None,
            message_id: self
                .expected_message_id
                .or_else(|| self.effective_message_id()),
            confirmation_digest: None,
            expires_at: None,
            next_step,
            error: Some(bridge_error(
                BridgeErrorCode::SimulationFailed,
                BridgeStage::Simulate,
                false,
                "re-simulation failed; do not sign and re-simulate after changes",
            )),
            warnings: Vec::new(),
            observed_at: now,
        })
    }
}

fn verify_preview_time(
    task: &BridgeTransferTask,
    preview: &BridgeStepPreview,
    now: Timestamp,
) -> Result<(), BridgeError> {
    if now.as_millis() <= 0 {
        return Err(contract_violation());
    }
    StepDigestTask::new()
        .run(StepDigestInput::ValidatePreviewWindow {
            issued_at: preview.issued_at(),
            expires_at: preview.expires_at(),
            now,
            last_observed: task.last_clock,
        })
        .into_verified()
}

/// Private inclusive measured-fee check owned by the bridge write-step task.
fn check_measured_fee(fee_bound: UsdcFee, measured: UsdcFee) -> Result<(), BridgeError> {
    if measured.base_units() > fee_bound.base_units() {
        return Err(bridge_error(
            BridgeErrorCode::FeeExceeded,
            BridgeStage::Execute,
            false,
            "re-quote and reconfirm because the measured fee exceeds the confirmed fee bound",
        ));
    }
    Ok(())
}
