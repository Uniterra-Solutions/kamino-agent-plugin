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
//!
//! Only the task machine, the task handle and the declared input/answer types
//! are public; reader, wire, JSON, HTTP and pure judgement internals stay
//! private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::decide_page_continuation;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::reader::PortfolioTask;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::reader::{PageContinuation, decide_page_continuation};
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::wire::parse_response;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::json::parse;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::http::HttpRequest;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::normalize_token;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::task::classify_portfolio_outcome;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::task::aggregate_portfolio_outcome;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::DEFAULT_MAX_PAGES;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::PortfolioConfig;
//! let _ = PortfolioConfig { base_url: String::new(), max_pages: 1 };
//! ```
//!
//! ```compile_fail
//! let config = kamino_agent_plugin_portfolio::PortfolioConfig::new("https://example.test");
//! let _ = config.max_pages;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_portfolio::collect_portfolio;
//! ```

mod http;
mod json;
mod reader;
mod wire;

#[cfg(test)]
mod tests;

/// Portfolio read task state machine and result classes.
pub mod task;

pub use http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
pub use reader::{PortfolioConfig, PortfolioTask};
pub use task::{PortfolioResultClass, PortfolioTaskOutcome, portfolio_read_flow};
