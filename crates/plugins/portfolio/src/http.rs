//! HTTP boundary for the portfolio source plugin.
//!
//! Only the raw HTTP exchange crosses this boundary over an injected transport.
//! The Host runtime selects and validates the one Portfolio API base URL; the
//! plugin carries no default endpoint, fallback or URL format revalidation.
//! Status codes, error bodies, network names and payload field names are
//! translated into shared core evidence types by the plugin, never leaked to
//! the host or components.

/// One outbound GET request issued by the portfolio plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }
}

/// One raw HTTP response returned by a transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

impl HttpResponse {
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
        }
    }

    pub fn ok(body: impl Into<String>) -> Self {
        Self::new(200, body)
    }
}

/// Transport-level failures are translated to evidence outcome classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    ConnectionFailed,
}

/// Injected HTTP double; production wiring supplies the concrete client.
pub trait HttpTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

impl<T: HttpTransport + ?Sized> HttpTransport for &T {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (**self).send(request)
    }
}
