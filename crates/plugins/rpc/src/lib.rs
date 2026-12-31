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
//! use uniclaviger_rpc::exchange::RpcTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_rpc::exchange::run_exchange;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_rpc::RpcTaskOutcome::new;
//! ```
//!
//! Private handle fields cannot be constructed from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_rpc::{RpcTask, RpcTransport};
//!
//! fn main(transport: &dyn RpcTransport) {
//!     let _ = RpcTask { transport };
//! }
//! ```

//! The complete position read internals stay private; only the task handle,
//! its checked request/result declarations and the read machine are exported:

//! ```compile_fail
//! use uniclaviger_rpc::position_read::PositionReadTask;
//! ```

//! ```compile_fail
//! use uniclaviger_rpc::PositionReadRequest;
//! use uniclaviger_data::shapes::AccountId;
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

use serde::{Deserialize, Serialize};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};
use uniclaviger_kernel::data;

pub use exchange::{RpcTask, ScanAccountsOutcome, ScanAccountsTask};
pub use position_read::{
    PositionBatchOutcome, PositionBatchTask, PositionReadBatchEntry, PositionReadEndpoint,
    PositionReadError, PositionReadOutcome, PositionReadRequest, PositionReadTask,
};
pub use task::{
    PositionReadResultClass, RpcResultClass, RpcTaskOutcome, ScanAccountsResultClass,
    position_batch_flow, position_read_flow, rpc_exchange_flow, scan_accounts_flow,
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
        AccountInfo {
            address: AccountId,
        },
    }
}

/// One decoded account returned by an account scan page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanAccount {
    pub address: AccountId,
    pub owner: AccountId,
    pub lamports: u64,
    pub executable: bool,
    pub data: Vec<u8>,
    pub slot: Option<Slot>,
}

data! {
    /// Input to one ScanAccounts page operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ScanAccountsRequest {
        pub url: String,
        pub program_id: AccountId,
        pub filters: Vec<AccountFilter>,
        pub data_slice: Option<DataSlice>,
        pub cursor: Option<String>,
        pub min_context_slot: Option<Slot>,
        pub confirmed: bool,
    }
}

/// Typed scan failure classification owned by the ScanAccounts operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanAccountsError {
    InvalidEndpoint,
    WrongNetwork,
    InvalidRequest,
    Redirected,
    TransportTimeout,
    TransportFailed,
    HttpRejected,
    JsonRpcRejected,
    UnsupportedMethod,
    RateLimited,
    ServerFailed,
    PaginationInterrupted,
    Truncated,
    DuplicateCursor,
    SlotMissing,
    SlotBelowFloor,
    MalformedResponse,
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

fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut index = 0;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let b0 = bytes[index];
        let b1 = if remaining > 1 { bytes[index + 1] } else { 0 };
        let b2 = if remaining > 2 { bytes[index + 2] } else { 0 };
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if remaining > 1 {
            out.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if remaining > 2 {
            out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ()> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut padding = 0usize;
    while padding < bytes.len() && bytes[bytes.len() - 1 - padding] == b'=' {
        padding += 1;
    }
    if padding > 2 {
        return Err(());
    }
    let data_len = bytes.len() - padding;
    if bytes[..data_len].contains(&b'=') {
        return Err(());
    }
    if padding > 0 && !bytes.len().is_multiple_of(4) {
        return Err(());
    }
    match data_len % 4 {
        0 => {
            if padding > 0 {
                return Err(());
            }
        }
        1 => return Err(()),
        2 => {
            if padding > 0 && padding != 2 {
                return Err(());
            }
        }
        3 => {
            if padding > 0 && padding != 1 {
                return Err(());
            }
        }
        _ => return Err(()),
    }

    let mut out = Vec::with_capacity(bytes.len() / 4 * 3 + 2);
    let mut index = 0;
    while index < data_len {
        let remaining = data_len - index;
        let chunk = if remaining >= 4 { 4 } else { remaining };
        let v0 = base64_value(bytes[index]).ok_or(())?;
        let v1 = base64_value(bytes[index + 1]).ok_or(())?;
        if chunk == 2 {
            if v1 & 0x0f != 0 {
                return Err(());
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else {
            let v2 = base64_value(bytes[index + 2]).ok_or(())?;
            if chunk == 3 {
                if v2 & 0x03 != 0 {
                    return Err(());
                }
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
            } else {
                let v3 = base64_value(bytes[index + 3]).ok_or(())?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
                out.push((v2 << 6) | v3);
            }
        }
        index += chunk;
    }
    Ok(out)
}
