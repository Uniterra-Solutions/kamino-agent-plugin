//! Generic JSON-RPC exchange plugin boundary declarations.
//!
//! The plugin owns only the RPC exchange task machine, its task handle and the
//! declared request, query, answer, transport and result-class types. Timeout,
//! retry and backoff scheduling stay in the Host outside every task machine.
//!
//! Only the task machine, task handle and declared boundary types are public;
//! exchange internals stay private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_rpc::exchange::RpcTask;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_rpc::exchange::run_exchange;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_rpc::RpcTaskOutcome::new;
//! ```
//!
//! Private handle fields cannot be constructed from outside the crate:
//!
//! ```compile_fail
//! use kamino_agent_plugin_rpc::{RpcTask, RpcTransport};
//!
//! fn main(transport: &dyn RpcTransport) {
//!     let _ = RpcTask { transport };
//! }
//! ```

//! The complete position read internals stay private; only the task handle,
//! its checked request/result declarations and the read machine are exported:

//! ```compile_fail
//! use kamino_agent_plugin_rpc::position_read::PositionReadTask;
//! ```

//! ```compile_fail
//! use kamino_agent_plugin_rpc::PositionReadRequest;
//! use kamino_agent_data::shapes::AccountId;
//!
//! fn main() {
//!     let _ = PositionReadRequest {
//!         endpoint: unreachable!(),
//!         network: unreachable!(),
//!         owner: unreachable!(),
//!         market: AccountId::new("market"),
//!         batch_addresses: Vec::new(),
//!         min_context_slot: None,
//!     };
//! }
//! ```

mod exchange;
mod position_read;

/// RPC exchange task state machine, result classes and terminal outcome.
pub mod task;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};
use kamino_agent_kernel::data;
use serde::{Deserialize, Serialize};

pub use exchange::RpcTask;
pub use position_read::{
    PositionBatchOutcome, PositionBatchTask, PositionReadAccount, PositionReadBatchEntry,
    PositionReadEndpoint, PositionReadError, PositionReadOutcome, PositionReadRequest,
    PositionReadTask,
};
pub use task::{
    PositionReadResultClass, RpcResultClass, RpcTaskOutcome, position_batch_flow,
    position_read_flow, rpc_exchange_flow,
};

data! {
    /// Optional byte slice requested for returned account data.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct DataSlice {
        pub offset: u64,
        pub length: u64,
    }
}

data! {
    /// Query issued by one generic RPC exchange.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RpcQuery {
        ProgramAccounts {
            program_id: AccountId,
            filters: Vec<AccountFilter>,
            data_slice: Option<DataSlice>,
            cursor: Option<String>,
        },
        AccountInfo {
            address: AccountId,
        },
    }
}

data! {
    /// Input to one RPC exchange task.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RpcCallRequest {
        pub url: String,
        pub query: RpcQuery,
    }
}

data! {
    /// Answer returned by one RPC exchange task.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RpcCallOutcome {
        pub result_class: RpcResultClass,
        pub context_slot: Option<Slot>,
        pub accounts: Vec<ChainAccount>,
        pub next_cursor: Option<String>,
        pub stop_reason: Option<StopReason>,
    }
}

/// One outbound HTTP POST issued through the injected RPC transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcHttpRequest {
    pub url: String,
    pub body: String,
}

/// One raw HTTP response returned by an RPC transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcHttpResponse {
    pub status: u16,
    pub body: String,
}

/// Transport-level failure classes kept free of third-party client types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpcTransportError {
    Timeout,
    ConnectionFailed,
}

/// Injected RPC POST transport; production wiring supplies the concrete client.
pub trait RpcTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError>;
}

impl<T: RpcTransport + ?Sized> RpcTransport for &T {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        (**self).post(request)
    }
}
