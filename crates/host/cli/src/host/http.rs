//! Host-owned blocking HTTP GET adapters for the portfolio and metrics
//! plugins. Each plugin declares its own injected transport port; the Host
//! adapts ureq (with TLS) to both without leaking client types.

use std::error::Error as StdError;
use std::io;
use std::time::Duration;

use uniclaviger_metrics as metrics_plugin;
use uniclaviger_portfolio as portfolio_plugin;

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
        if !super::endpoint::is_valid_outbound_url(url) {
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

struct PortfolioUreqTransport {
    client: UreqGetClient,
}

impl portfolio_plugin::HttpTransport for PortfolioUreqTransport {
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

struct MetricsUreqTransport {
    client: UreqGetClient,
}

impl metrics_plugin::HttpTransport for MetricsUreqTransport {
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

pub(super) fn ureq_portfolio_transport(
    timeout: Duration,
) -> Box<dyn portfolio_plugin::HttpTransport> {
    Box::new(PortfolioUreqTransport {
        client: UreqGetClient::new(timeout),
    })
}

pub(super) fn ureq_metrics_transport(timeout: Duration) -> Box<dyn metrics_plugin::HttpTransport> {
    Box::new(MetricsUreqTransport {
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
    fn malformed_url_is_connection_failed_without_touching_the_network() {
        let client = UreqGetClient::new(Duration::from_millis(50));
        let result = client.get("http://[");
        assert!(matches!(result, Err(GetFailure::ConnectionFailed)));
    }
}
