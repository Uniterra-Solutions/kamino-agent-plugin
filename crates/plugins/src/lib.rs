//! Plugin layer: accidental complexity behind declared task state machines.
//!
//! Each plugin owns its external I/O boundaries (HTTP transport, account
//! source, metrics source, local setting store, terminal streams) and reports
//! only process state, events and terminal result classes to callers. Business
//! judgement inside each plugin is extracted into pure functions; I/O stays in
//! a thin outer layer. Plugins never call each other and never depend on the
//! host layer.

pub mod klend;
pub mod metrics;
pub mod portfolio;
pub mod store;
pub mod terminal;
