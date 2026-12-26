//! Scope oracle price decoding plugin.
//!
//! This crate is the Scope plugin boundary. It depends only on the kernel and
//! shared data shapes: it never depends on another plugin, the Host, Anchor,
//! the scope-types runtime or any network/clock/signing capability. The
//! read-only decode task machine and the rest of the public surface are frozen
//! by the Scope contract slices.

use kamino_agent_data as _;
use kamino_agent_kernel as _;
