//! Pure cross-boundary data shapes shared across layers.
//!
//! This crate holds only declarations of shape: identifiers, values, evidence,
//! reports, request/result envelopes and embedded contract shapes. Constructors
//! with structural invariants narrow their own input domain and deserialization
//! goes through the same constructors. Judgement and policy live in the
//! components crate.
//!
//! Judgement methods are intentionally absent from data shapes; callers use
//! pure functions in `uniclaviger-components` instead:
//!
//! ```compile_fail
//! use uniclaviger_data::shapes::ExactDecimal;
//! let value = ExactDecimal::parse("0").unwrap();
//! let _ = value.is_zero();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::shapes::ExactDecimal;
//! let value = ExactDecimal::parse("-0.0446").unwrap();
//! let _ = value.is_negative();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::shapes::{Slot, SlotRange};
//! let _ = SlotRange::new(None, None).matches(Slot(1));
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::shapes::{Binding, Revision};
//! let _ = Binding::unbound(Revision::INITIAL).is_bound();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::contracts::ProcessResult;
//! let result: ProcessResult<u64> = ProcessResult::Completed(1);
//! let _ = result.class();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::contracts::{FieldRequirement, FieldRequirementStatus};
//! use uniclaviger_data::positions::load_field_catalog;
//! let catalog = load_field_catalog().unwrap();
//! let _ = FieldRequirement::from_contract(catalog.get("common.wallet").unwrap());
//! ```

/// Core cross-boundary shapes: identifiers, observations, evidence and reports.
pub mod shapes;

/// Cross-boundary request, result and evidence contract shapes.
pub mod contracts;

/// Embedded contract file shapes, constants and compile-time loaders.
pub mod positions;

/// Pure data shapes for KLend collateral write intents, plans and reports.
pub mod write;

/// Frozen v2 KLend position-management data shapes.
pub mod position;

/// Frozen Scope price decoding shapes and source-usage limits.
pub mod oracle;

/// Pure CLI-facing signer protocol data (no control protocol or secrets).
pub mod signer;

pub mod bridge;
