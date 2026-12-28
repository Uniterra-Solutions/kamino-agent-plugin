#![allow(dead_code)]
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use uniclaviger_cctp::{IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError};

#[derive(Debug, Clone)]
pub enum IrisReply {
    Response {
        status: u16,
        body: String,
        retry_after: Option<u64>,
    },
    Timeout,
    ConnectionFailed,
    ConnectionReset,
}

impl IrisReply {
    pub fn ok(body: impl Into<String>) -> Self {
        Self::Response {
            status: 200,
            body: body.into(),
            retry_after: None,
        }
    }
    pub fn status(status: u16, body: impl Into<String>) -> Self {
        Self::Response {
            status,
            body: body.into(),
            retry_after: None,
        }
    }
    pub fn rate_limited(retry_after: u64) -> Self {
        Self::Response {
            status: 429,
            body: "{}".to_string(),
            retry_after: Some(retry_after),
        }
    }
}

struct IrisState {
    fees: Vec<IrisReply>,
    allowance: Vec<IrisReply>,
    messages: Vec<IrisReply>,
    trace: Vec<String>,
}

#[derive(Clone)]
pub struct ScriptedIris {
    inner: Rc<RefCell<IrisState>>,
}

impl ScriptedIris {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(IrisState {
                fees: Vec::new(),
                allowance: Vec::new(),
                messages: Vec::new(),
                trace: Vec::new(),
            })),
        }
    }
    pub fn push_fees(&self, reply: IrisReply) {
        self.inner.borrow_mut().fees.push(reply);
    }
    pub fn push_allowance(&self, reply: IrisReply) {
        self.inner.borrow_mut().allowance.push(reply);
    }
    pub fn push_message(&self, reply: IrisReply) {
        self.inner.borrow_mut().messages.push(reply);
    }
    pub fn trace(&self) -> Vec<String> {
        self.inner.borrow().trace.clone()
    }
    pub fn count_messages(&self) -> usize {
        self.inner
            .borrow()
            .trace
            .iter()
            .filter(|url| url.contains("/messages/"))
            .count()
    }
    pub fn clear_trace(&self) {
        self.inner.borrow_mut().trace.clear();
    }
    fn next(queue: &mut Vec<IrisReply>, default: IrisReply) -> IrisReply {
        if queue.is_empty() {
            default
        } else {
            queue.remove(0)
        }
    }
}

impl Default for ScriptedIris {
    fn default() -> Self {
        Self::new()
    }
}

impl IrisHttpTransport for ScriptedIris {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        let mut state = self.inner.borrow_mut();
        state.trace.push(request.url.clone());
        let reply = if request.url.contains("/fees/") {
            Self::next(
                &mut state.fees,
                IrisReply::ok(
                    r#"[{"finalityThreshold":1000,"minimumFee":1},{"finalityThreshold":2000,"minimumFee":0}]"#,
                ),
            )
        } else if request.url.contains("allowance") {
            Self::next(
                &mut state.allowance,
                IrisReply::ok(
                    r#"{"allowance":1000000000000,"lastUpdated":"2026-12-28T13:16:20.706Z"}"#,
                ),
            )
        } else if request.url.contains("/messages/") {
            Self::next(
                &mut state.messages,
                IrisReply::status(404, r#"{"messages":[]}"#),
            )
        } else {
            IrisReply::status(404, "{}")
        };
        match reply {
            IrisReply::Response {
                status,
                body,
                retry_after,
            } => {
                let mut response = IrisHttpResponse::new(status, body);
                if let Some(seconds) = retry_after {
                    response = response.with_retry_after(seconds);
                }
                Ok(response)
            }
            IrisReply::Timeout => Err(IrisTransportError::Timeout),
            IrisReply::ConnectionFailed => Err(IrisTransportError::ConnectionFailed),
            IrisReply::ConnectionReset => Err(IrisTransportError::ConnectionReset),
        }
    }
}
