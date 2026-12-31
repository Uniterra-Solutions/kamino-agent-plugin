//! Cross-chain bridge transfer component: step digests, policy gates, write
//! step machines, attestation status/resume planning and durable step sessions.
//!
//! The component reads only frozen bridge shapes and task declarations from
//! `uniclaviger-data` and `uniclaviger-component-task-contract`. It never
//! names a chain adapter or plugin implementation, performs no I/O, reads no
//! clock, keeps no sleep/retry/attestation waiting inside a state machine, and
//! never holds key material. Time, slots, receipts and attestation answers are
//! supplied by the Host as discrete typed events.
//!
//! Only the public task machines, sessions, ListRoutes/CheckProtocolAmount/
//! QuoteTransfer/PrepareTransfer/ResolveEvidence/StepDigest operations and
//! status/resume planner are exported. The raw canonical encoder, private
//! digest judgement helpers and bare policy validation helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::canonical_payload;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::judge_step_digest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::policy::prepare_transfer_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::BridgeTransferTask;
//! let _ = BridgeTransferTask {
//!     record: unreachable!(),
//! };
//! ```

use uniclaviger_component_task_contract as _;

mod digest;
mod policy;
mod status;

/// Host-facing bridge write-step machines and sessions.
pub mod task;

pub use digest::{
    BridgeStepBinding, BridgeStepPreview, StepDigestInput, StepDigestOutcome, StepDigestTask,
    step_digest_flow,
};
pub use policy::{
    BridgeExecutionAuthority, BridgeRequestMode, CheckProtocolAmountInput,
    CheckProtocolAmountOutcome, CheckProtocolAmountTask, ListRoutesInput, ListRoutesOutcome,
    ListRoutesTask, PrepareRecipientFact, PrepareTransferAllowanceFact,
    PrepareTransferAllowanceRequest, PrepareTransferApproval, PrepareTransferOutcome,
    PrepareTransferQuoteFact, PrepareTransferQuoteRequest, PrepareTransferRecipientInput,
    PrepareTransferStep, PrepareTransferTask, QuoteTransferCosts, QuoteTransferCostsRequest,
    QuoteTransferFailure, QuoteTransferInput, QuoteTransferOutcome, QuoteTransferStep,
    QuoteTransferTask, check_protocol_amount_flow, list_routes_flow, prepare_transfer_flow,
    quote_transfer_flow,
};
pub use status::{
    BridgeAttestationSession, BridgeResumeAction, EvidenceExpectation, InspectTransferAnswer,
    InspectTransferInput, InspectTransferOutcome, InspectTransferTask,
    ObservedDestinationEvidence, ObservedMessageEvidence, ObservedProofEvidence,
    ObservedSourceEvidence, ProofEvidenceState, ProofQueryRequest, RecordTransition,
    RefreshProofAnswer, RefreshProofInput, RefreshProofOutcome, RefreshProofTask,
    ResolveEvidenceInput, ResolveEvidenceOutcome, ResolveEvidenceTask, ResolvedEvidence,
    ResolvedMessageEvidence, ResolvedRecordEvidence, ResumeTransferAnswer, ResumeTransferInput,
    ResumeTransferOutcome, ResumeTransferTask, SelectMessageInput, SelectMessageOutcome,
    SelectMessageTask, SourceEvidenceState, StatusResolution, bridge_attestation_flow,
    inspect_transfer_flow, refresh_proof_flow, resolve_evidence_flow, resume_transfer_flow,
    select_message_flow,
};
pub use task::{
    ApproveGateTask, ApproveInput, ApproveOutcome, ApproveTask, BridgeTaskRequirement,
    BridgeTaskStep, BridgeTransferTask, BurnAllowanceDecision, BurnExecutionTask, BurnGateTask,
    BurnInput, BurnOutcome, BurnTask, ReceiveGateTask, ReceiveInput, ReceiveIntent, ReceiveOutcome,
    ReceiveTask, approve_flow, bridge_step_execution_flow, bridge_step_simulation_flow, burn_flow,
    receive_flow,
};
