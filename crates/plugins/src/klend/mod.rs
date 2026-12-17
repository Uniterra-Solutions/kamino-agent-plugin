//! KLend direct-account read plugin.
//!
//! Pure fixed-point operations and independent obligation/reserve layout
//! decoding are combined with an offline/simulated RPC source to return account
//! facts, reserve conversions and unresolved gaps as [`ExternalEvidence`].
//!
//! [`ExternalEvidence`]: kamino_agent_data::contracts::ExternalEvidence

pub mod fixed;
pub mod layout;
pub mod read;
pub mod rpc;
pub mod task;

pub use fixed::{
    FixedPointError, SCALE_EXPONENT, SCALE_SF, ScaledFactor, WideUint, accrue_borrow_sf,
    accrue_borrow_to_token_amount, certificate_to_token_amount, collateral_to_liquidity_atoms,
    liquidity_sf, render_atoms, scaled_fraction_to_token_amount,
};
pub use layout::{
    DecodeError, DecodedBorrow, DecodedDeposit, DecodedObligation, DecodedReserve,
    OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR, OBLIGATION_LAYOUT, RESERVE_DATA_LEN,
    RESERVE_DISCRIMINATOR, RESERVE_LAYOUT, decode_obligation, decode_reserve,
};
pub use read::{KlendTask, collect_klend_evidence, run_klend_task};
pub use rpc::{AccountResponse, KlendAccountSource, RawRpcAccount, ScanPage};
pub use task::{KlendResultClass, KlendTaskOutcome, classify_klend_outcome, klend_read_flow};
