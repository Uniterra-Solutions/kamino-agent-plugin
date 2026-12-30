//! Host-owned shared HTTP URL format validation and blocking HTTP GET adapters
//! for the portfolio and metrics plugins.
//!
//! This module is the single owner of outbound read-only endpoint URL format
//! validation and the shared pre-I/O guard. Each plugin declares its own
//! injected transport port and receives only one Host-validated URL plus a
//! transport; the Host adapts ureq (with TLS) to both without leaking client
//! types and never lets a plugin select a default or fall back.

use std::error::Error as StdError;
use std::fmt;
use std::io;
use std::time::Duration;

use uniclaviger_data::contracts::StopReason;
use uniclaviger_metrics as metrics_plugin;
use uniclaviger_portfolio as portfolio_plugin;
use uniclaviger_rpc::PositionReadEndpoint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndpointError {
    Blank,
    Unsupported,
    Malformed,
}

impl EndpointError {
    pub(super) fn stop_reason(self) -> StopReason {
        match self {
            EndpointError::Blank | EndpointError::Unsupported => StopReason::Unsupported,
            EndpointError::Malformed => StopReason::SourceFailed,
        }
    }
}

/// One validated Host endpoint. `Debug` never prints the URL because provider
/// URLs may contain credentials in their path or query.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct HostEndpoint {
    url: String,
}

impl HostEndpoint {
    pub(super) fn parse(raw: &str) -> Result<Self, EndpointError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(EndpointError::Blank);
        }
        let lower = trimmed.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(EndpointError::Unsupported);
        }
        if lower.contains("devnet") || lower.contains("testnet") {
            return Err(EndpointError::Unsupported);
        }
        match PositionReadEndpoint::parse(trimmed) {
            Ok(endpoint) => Ok(Self {
                url: endpoint.as_str().to_string(),
            }),
            Err(_) => Err(EndpointError::Malformed),
        }
    }

    pub(super) fn as_str(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for HostEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostEndpoint(<redacted>)")
    }
}

/// Shared Host outbound URL guard used by the HTTP/RPC adapters before
/// touching the network. Unvalidated values fail closed without a connection.
pub(super) fn is_valid_outbound_url(url: &str) -> bool {
    HostEndpoint::parse(url).is_ok()
}

struct UreqGetClient {
    agent: ureq::Agent,
}

enum GetFailure {
    Timeout,
    ConnectionFailed,
}

impl UreqGetClient {
    fn new(timeout: Duration) -> Self {
        let timeout = bounded_timeout(timeout);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .timeout(timeout)
            .build();
        Self { agent }
    }

    fn get(&self, url: &str) -> Result<(u16, String), GetFailure> {
        if !is_valid_outbound_url(url) {
            return Err(GetFailure::ConnectionFailed);
        }
        match self.agent.get(url).call() {
            Ok(response) => {
                let status = response.status();
                response
                    .into_string()
                    .map(|body| (status, body))
                    .map_err(|error| classify_io_error(&error))
            }
            Err(ureq::Error::Status(status, response)) => response
                .into_string()
                .map(|body| (status, body))
                .map_err(|error| classify_io_error(&error)),
            Err(ureq::Error::Transport(transport)) => Err(classify_transport_error(&transport)),
        }
    }
}

fn bounded_timeout(timeout: Duration) -> Duration {
    if timeout.is_zero() {
        Duration::from_millis(1)
    } else {
        timeout
    }
}

fn classify_io_error(error: &io::Error) -> GetFailure {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => GetFailure::Timeout,
        _ => GetFailure::ConnectionFailed,
    }
}

fn classify_transport_error(transport: &ureq::Transport) -> GetFailure {
    let mut source = transport.source();
    while let Some(error) = source {
        if let Some(io_error) = error.downcast_ref::<io::Error>()
            && matches!(
                io_error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            )
        {
            return GetFailure::Timeout;
        }
        source = error.source();
    }
    let message = transport.to_string().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        GetFailure::Timeout
    } else {
        GetFailure::ConnectionFailed
    }
}

struct UreqGetTransport {
    client: UreqGetClient,
}

impl portfolio_plugin::HttpTransport for UreqGetTransport {
    fn send(
        &self,
        request: &portfolio_plugin::HttpRequest,
    ) -> Result<portfolio_plugin::HttpResponse, portfolio_plugin::TransportError> {
        match self.client.get(&request.url) {
            Ok((status, body)) => Ok(portfolio_plugin::HttpResponse::new(status, body)),
            Err(GetFailure::Timeout) => Err(portfolio_plugin::TransportError::Timeout),
            Err(GetFailure::ConnectionFailed) => {
                Err(portfolio_plugin::TransportError::ConnectionFailed)
            }
        }
    }
}

impl metrics_plugin::HttpTransport for UreqGetTransport {
    fn send(
        &self,
        request: &metrics_plugin::HttpRequest,
    ) -> Result<metrics_plugin::HttpResponse, metrics_plugin::TransportError> {
        match self.client.get(&request.url) {
            Ok((status, body)) => Ok(metrics_plugin::HttpResponse::new(status, body)),
            Err(GetFailure::Timeout) => Err(metrics_plugin::TransportError::Timeout),
            Err(GetFailure::ConnectionFailed) => {
                Err(metrics_plugin::TransportError::ConnectionFailed)
            }
        }
    }
}

/// Shared fail-closed GET transport for offline, non-mainnet and Host-rejected
/// endpoint paths. It issues zero external I/O requests.
pub(super) struct RejectedHttpTransport;

impl portfolio_plugin::HttpTransport for RejectedHttpTransport {
    fn send(
        &self,
        _request: &portfolio_plugin::HttpRequest,
    ) -> Result<portfolio_plugin::HttpResponse, portfolio_plugin::TransportError> {
        Err(portfolio_plugin::TransportError::ConnectionFailed)
    }
}

impl metrics_plugin::HttpTransport for RejectedHttpTransport {
    fn send(
        &self,
        _request: &metrics_plugin::HttpRequest,
    ) -> Result<metrics_plugin::HttpResponse, metrics_plugin::TransportError> {
        Err(metrics_plugin::TransportError::ConnectionFailed)
    }
}

pub(super) fn ureq_portfolio_transport(
    timeout: Duration,
) -> Box<dyn portfolio_plugin::HttpTransport> {
    Box::new(UreqGetTransport {
        client: UreqGetClient::new(timeout),
    })
}

pub(super) fn ureq_metrics_transport(timeout: Duration) -> Box<dyn metrics_plugin::HttpTransport> {
    Box::new(UreqGetTransport {
        client: UreqGetClient::new(timeout),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_and_transport_failures_map_to_declared_transport_error_classes() {
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "timed out");
        let would_block = io::Error::new(io::ErrorKind::WouldBlock, "would block");
        let refused = io::Error::new(io::ErrorKind::ConnectionRefused, "refused");
        let dns = io::Error::new(io::ErrorKind::NotFound, "dns");
        assert!(matches!(classify_io_error(&timeout), GetFailure::Timeout));
        assert!(matches!(
            classify_io_error(&would_block),
            GetFailure::Timeout
        ));
        assert!(matches!(
            classify_io_error(&refused),
            GetFailure::ConnectionFailed
        ));
        assert!(matches!(
            classify_io_error(&dns),
            GetFailure::ConnectionFailed
        ));
        assert_eq!(bounded_timeout(Duration::ZERO), Duration::from_millis(1));
        assert_eq!(
            bounded_timeout(Duration::from_secs(3)),
            Duration::from_secs(3)
        );
    }

    #[test]
    fn host_endpoint_validates_format_and_rejects_other_networks() {
        let valid = HostEndpoint::parse("  https://rpc.example:8443/rpc?key=secret  ").unwrap();
        assert_eq!(valid.as_str(), "https://rpc.example:8443/rpc?key=secret");
        let debug = format!("{valid:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("secret"));
        for raw in [
            "",
            "   ",
            "ftp://rpc.example/rpc",
            "https://user:pass@rpc.example/rpc",
            "https://rpc.example/rpc#fragment",
            "https://api.devnet.solana.com",
            "https://api.testnet.solana.com",
            "https://rpc.example/r pc",
            "not-a-url",
        ] {
            assert!(HostEndpoint::parse(raw).is_err(), "raw={raw:?}");
        }
        assert_eq!(HostEndpoint::parse(""), Err(EndpointError::Blank));
        assert_eq!(
            HostEndpoint::parse("ftp://rpc.example/rpc"),
            Err(EndpointError::Unsupported)
        );
        assert_eq!(
            HostEndpoint::parse("https://user:pass@rpc.example/rpc"),
            Err(EndpointError::Malformed)
        );
    }

    #[test]
    fn malformed_url_is_connection_failed_without_touching_the_network() {
        let client = UreqGetClient::new(Duration::from_millis(50));
        let result = client.get("http://[");
        assert!(matches!(result, Err(GetFailure::ConnectionFailed)));
    }
}
