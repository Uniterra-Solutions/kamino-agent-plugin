//! KLend direct-account read and collateral planning plugin.
//!
//! Pure fixed-point operations and independent obligation/reserve layout
//! decoding are combined with an offline/simulated RPC source to return account
//! facts, reserve conversions and unresolved gaps as [`ExternalEvidence`], and
//! to discover obligations and plan canonical deposit/withdraw transactions.
//!
//! Only the KLend read task machine, collateral planning task handle and
//! declared input/answer types are public; fixed-point, layout, decoding,
//! planning and RPC internals stay private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::liquidity_sf;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::certificate_to_token_amount;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::render_atoms;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::WideUint;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::ScaledFactor;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::decode_obligation;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::decode_reserve;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::DecodedReserve;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::OBLIGATION_LAYOUT;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::collect_klend_evidence;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::read::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::read::KlendTask;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::rpc::KlendAccountSource;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::task::classify_klend_outcome;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed_error_gap;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::collateral::plan_deposit_impl;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::KlendCollateralTask;
//! let _ = KlendCollateralTask { source: unreachable!() };
//! ```
//!
//! [`ExternalEvidence`]: kamino_agent_data::contracts::ExternalEvidence

mod collateral;
mod fixed;
mod layout;
mod position;
#[path = "position_borrow.rs"]
mod position_borrow;
#[path = "position_deposit.rs"]
mod position_deposit;
#[path = "position_repay.rs"]
mod position_repay;
#[path = "position_withdraw.rs"]
mod position_withdraw;
mod read;
mod rpc;

#[cfg(test)]
mod tests;

/// KLend read task state machine and result classes.
pub mod task;

pub use collateral::{
    CollateralPlanContext, DepositPlanRequest, KlendCollateralTask, KlendSimulationClassifier,
    ObligationDiscoveryRequest, ObligationTargetRequest, ReserveTargetRequest, SimulationFailure,
    WithdrawPlanRequest,
};
pub use position::PositionPlannerTask;
pub use read::KlendTask;
pub use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
pub use task::{KlendResultClass, KlendTaskOutcome, klend_read_flow};
