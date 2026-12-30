//! HTTP boundary declared by the metrics plugin itself.
//!
//! The plugin only sees raw GET exchanges across this port; the Host runtime
//! selects and validates the one Metrics API base URL and supplies the concrete
//! transport, so the plugin carries no default endpoint, fallback or URL format
//! revalidation. Status codes, transport errors, periods, currencies and field
//! values are translated inside the plugin.

/// One outbound GET request issued by the metrics source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }
}

/// One raw HTTP response returned by an injected metrics transport.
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

/// Transport-level failures mapped to metrics stop reasons by the plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    ConnectionFailed,
}

/// Injected metrics HTTP double; production wiring supplies the concrete client.
pub trait HttpTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

impl<T: HttpTransport + ?Sized> HttpTransport for &T {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (**self).send(request)
    }
}
