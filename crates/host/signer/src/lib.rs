//! Independent Signer Host skeleton: unlock state machine and binary contract
//! only. T3 adds serve/unlock/lock/status, sockets, caching and OpenSSL tasks.
//!
//! The Signer Host depends on data, task-contract, kernel and the
//! openssl-signer plugin; it never depends on the CLI host:
//!
//! ```compile_fail
//! use kamino_agent_host_signer::host_internal::unlock_key;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::Host;
//! ```
use kamino_agent_component_task_contract as _;
use kamino_agent_plugin_openssl_signer as _;

mod host_internal;

/// Binary name of the independent Signer Host executable.
pub const SIGNER_HOST_BINARY: &str = "kamino-signer";

/// Sign-socket and control-socket task names owned by the Signer Host. The
/// sign socket accepts only `GetIdentity` and `SignMessage`; the control
/// socket accepts only `Unlock`, `Lock` and `Status`.
pub const SIGNER_HOST_TASKS: &[&str] = &["GetIdentity", "SignMessage", "Unlock", "Lock", "Status"];

kamino_agent_kernel::machine! {
    /// Signer Host cached-unlock lifecycle skeleton. Idle timeout is an
    /// external timer event; no scheduling state lives in the table.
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
