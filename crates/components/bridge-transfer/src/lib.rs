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
//! QuoteTransfer operations, digest/preview builder, policy gates and
//! status/resume planner are exported. The raw canonical encoder, internal
//! verification helpers and bare policy validation functions stay private:
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::canonical_payload;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::verify_record_payload;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::policy::validate_preview_time;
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

pub use digest::{BridgeStepBinding, BridgeStepPreview};
pub use policy::{
    BridgeApprovalDecision, BridgeExecutionAuthority, BridgePolicyDecision, BridgePolicyEvent,
    BridgePolicyOutcome, BridgePolicySession, BridgePrecheckRequest, BridgeRequestMode,
    CheckProtocolAmountInput, CheckProtocolAmountOutcome, CheckProtocolAmountTask,
    ListRoutesInput, ListRoutesOutcome, ListRoutesTask, QuoteTransferCosts,
    QuoteTransferCostsRequest, QuoteTransferFailure, QuoteTransferInput,
    QuoteTransferOutcome, QuoteTransferStep, QuoteTransferTask, bridge_policy_flow,
    check_protocol_amount_flow, list_routes_flow, quote_transfer_flow,
};
pub use status::{
    BridgeAttestationSession, BridgeCandidateSelection, BridgeResumeAction, BridgeResumePlan,
    bridge_attestation_flow,
};
pub use task::{
    BridgeTaskRequirement, BridgeTaskStep, BridgeTransferTask, bridge_step_execution_flow,
    bridge_step_simulation_flow,
};
