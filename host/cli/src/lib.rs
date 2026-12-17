//! Host layer crate: table-driven Host actor, lifecycle stack and the
//! `kamino-agent` binary.
//!
//! The Host only wires declared task machines by value. Concrete component
//! and plugin implementations are assembled by the wiring adapter in
//! [`host::RealTaskRunner`]; the Host itself reads the single clock inlet,
//! authorizes the exclusive store task and releases acquired resources in
//! reverse order.

pub mod host;

pub use host::*;
