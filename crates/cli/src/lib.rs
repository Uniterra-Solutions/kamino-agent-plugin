//! CLI host crate: table-driven Host actor and the `kamino-agent` binary.
//!
//! Concrete plugin implementations live in `kamino-agent-plugins`; the Host
//! only wires declared tasks by value and never reaches into plugin internals.

pub mod host;
