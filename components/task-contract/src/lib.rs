//! Shared component-layer task declarations, write authority and declaration
//! shapes only.
//!
//! These declarations are shared by the binding, query and reconciliation
//! component crates. The task contract module keeps only the abstract task
//! declarations passed by value to the Host; every pure judgement helper lives
//! inside the crate that uses it.
//!
//! Judgement helpers are not public exports of this declaration crate:
//!
//! ```compile_fail
//! use kamino_agent_component_task_contract::results::issue_from_safe_error;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_task_contract::values::exact_decimal_is_zero;
//! ```

/// Abstract task declarations and write authority.
pub mod contracts;
