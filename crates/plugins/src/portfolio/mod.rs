//! Portfolio source plugin.
//!
//! Reads the public portfolio product sections (lending, multiply, leverage,
//! earn, privateCredit, liquidity, staking and withdrawal tickets) through an
//! injected HTTP transport and translates the wire payload into shared
//! [`kamino_agent_data::contracts::ExternalEvidence`].
//!
//! The plugin owns transport pagination, HTTP status/error translation,
//! unsupported-network reporting, duplicate/conflict preservation and
//! per-section sync evidence. It never swallows a source error into an empty
//! observation list.

mod http;
mod json;
mod reader;
pub mod task;
mod wire;

pub use http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
pub use reader::{
    DEFAULT_MAX_PAGES, PageContinuation, PortfolioConfig, PortfolioTask, collect_portfolio,
    decide_page_continuation, run_portfolio_task,
};
pub use task::{
    PortfolioResultClass, PortfolioTaskOutcome, aggregate_portfolio_outcome,
    classify_portfolio_outcome, portfolio_read_flow,
};
