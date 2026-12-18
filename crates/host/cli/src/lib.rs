//! Host layer crate: table-driven Host actor, lifecycle stack and the
//! `kamino-agent` binary.
//!
//! The Host only wires declared task machines by value. Concrete component
//! and plugin implementations are assembled by the wiring adapter in
//! [`host::RealTaskRunner`]; the Host itself reads the single clock inlet,
//! authorizes the exclusive store task and releases acquired resources in
//! reverse order.
//!
//! The outward contract is the declared Host task machines in
//! [`host::machine`], the Host actor/lifecycle/task-runner handles and their
//! declared input/answer/outcome types. Internal wiring helpers, modules and
//! configuration fields stay private:
//!
//! ```compile_fail
//! use kamino_agent_host::host::lifecycle::HostLifecycle;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::tasks::RealTaskRunner;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::tasks::OfflineHttpTransport;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::tasks::OfflineKlendSource;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::route_command;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::binding_outcome_event;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::query_outcome_event;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::HostRun;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::BindingPending;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::QueryPending;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::host::QueryFlowOutcome;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_host::HostConfig;
//!
//! fn main() {
//!     let _ = HostConfig {
//!         page_version: todo!(),
//!         query_plan: todo!(),
//!     };
//! }
//! ```
//!
//! ```compile_fail
//! let config = kamino_agent_host::HostConfig::standard();
//! let _ = config.query_plan;
//! ```

pub mod host;

pub use host::*;

fn binding_wallet(
    binding: &kamino_agent_data::shapes::Binding,
) -> Option<kamino_agent_data::shapes::WalletAddress> {
    binding.wallet().cloned()
}
