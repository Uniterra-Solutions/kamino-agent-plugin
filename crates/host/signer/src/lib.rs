//! Independent Signer Host library: unlock cache state machine, `uniclaviger-signer`
//! binary contract, sign/control socket servers and control clients.
//!
//! The Signer Host depends on data, task-contract, kernel and the
//! openssl-signer plugin; it never depends on the CLI host:
//!
//! ```compile_fail
//! use uniclaviger_host_signer::host_internal::unlock_key;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_host::host::Host;
//! ```
use uniclaviger_component_task_contract as _;
use uniclaviger_openssl_signer as _;

mod engine;
mod host_internal;
mod server;

pub use engine::{
    AllocateEventInput, AllocateEventOutcome, AllocateEventTask, AuditEvent,
    DEFAULT_COOLDOWN_SECS, DEFAULT_IDLE_TIMEOUT_SECS, DEFAULT_MAX_FRAME_BYTES,
    DEFAULT_MAX_UNLOCK_ATTEMPTS, DEFAULT_SOCKET_TIMEOUT_SECS, GetIdentityV1Input,
    GetIdentityV1Outcome, GetIdentityV1Task, GetIdentityV2Input, GetIdentityV2Outcome,
    GetIdentityV2Task, LockInput, LockOutcome, LockReason, LockTarget, LockTask,
    MAX_COOLDOWN_SECS, MAX_IDLE_TIMEOUT_SECS, MAX_MAX_FRAME_BYTES, MAX_MAX_UNLOCK_ATTEMPTS,
    MAX_SOCKET_TIMEOUT_SECS, MIN_COOLDOWN_SECS, MIN_IDLE_TIMEOUT_SECS, MIN_MAX_FRAME_BYTES,
    MIN_MAX_UNLOCK_ATTEMPTS, MIN_SOCKET_TIMEOUT_SECS, RetireEventInput, RetireEventOutcome,
    RetireEventTask, SignChannel, SignEventInput, SignEventOutcome, SignEventTask,
    SignMessageV1Input, SignMessageV1Outcome, SignMessageV1Task,
    SignMessageV2Input, SignMessageV2Outcome, SignMessageV2Task, SignerEngine, SignerHostConfig,
    StatusInput, StatusOutcome, StatusTarget, StatusTask, UnlockInput, UnlockOutcome, UnlockTask,
    allocate_event_flow, get_identity_v1_flow, get_identity_v2_flow, lock_flow, retire_event_flow,
    sign_event_flow, sign_message_v1_flow, sign_message_v2_flow, status_flow, unlock_flow,
};
pub use server::{
    CONTROL_FRAME_VERSION, CONTROL_FRAME_VERSION_V2, CONTROL_MAX_FRAME_BYTES, LockCommandOutcome,
    SIGN_FRAME_VERSION, SIGN_FRAME_VERSION_V2, SlotControlError, StatusCommandOutcome,
    UnlockCommandOutcome, lock_command, serve, serve_flow, status_command, unlock_command,
};

/// Binary name of the independent Signer Host executable.
pub const SIGNER_HOST_BINARY: &str = "uniclaviger-signer";

/// Sign-socket and control-socket task names owned by the Signer Host. The
/// sign socket accepts only `GetIdentity` and `SignMessage`; the control
/// socket accepts only `Unlock`, `Lock` and `Status`.
pub const SIGNER_HOST_TASKS: &[&str] = &["GetIdentity", "SignMessage", "Unlock", "Lock", "Status"];

uniclaviger_kernel::machine! {
    /// Signer Host cached-unlock lifecycle skeleton. Idle timeout is an
    /// external timer event; no scheduling state lives in the table. Lock
    /// transitions are owned by the `lock_flow`/`LockTask` operation.
    pub signer_unlock_flow {
        initial: Locked;
        states { Locked, Unlocked }
        terminal {}
        events {
            UnlockOk, UnlockFailed, SignMessage, Lock, IdleTimeout, ProcessEnd,
            KeyFileChanged
        }
        open {}
        transitions {
            Locked {
                UnlockOk => Unlocked,
                UnlockFailed => Locked,
                SignMessage => Locked,
                Lock => Locked,
                IdleTimeout => Locked,
                ProcessEnd => Locked,
                KeyFileChanged => Locked,
            }
            Unlocked {
                UnlockOk => Unlocked,
                UnlockFailed => Unlocked,
                SignMessage => Unlocked,
                Lock => Locked,
                IdleTimeout => Locked,
                ProcessEnd => Locked,
                KeyFileChanged => Locked,
            }
        }
    }
}
