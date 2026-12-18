//! RPC exchange task handle.
//!
//! T1 provides only the declared handle skeleton; the JSON-RPC encoding,
//! response decoding and state-machine driving are implemented in T2.

use crate::task::RpcTaskOutcome;
use crate::{RpcCallRequest, RpcTransport};

/// RPC exchange task wrapper over an injected transport.
pub struct RpcTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> RpcTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one RPC exchange task through its declared state machine.
    ///
    /// The T2 implementation replaces this explicit unimplemented skeleton.
    pub fn run(&self, request: &RpcCallRequest) -> RpcTaskOutcome {
        let _ = (self.transport, request);
        unimplemented!("rpc_exchange_flow implementation is delivered in T2")
    }
}
