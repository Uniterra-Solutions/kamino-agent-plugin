//! JSON-RPC read plugin boundary declarations.
//!
//! The plugin owns the ReadAccount, ReadBatch, ScanAccounts, CheckNetwork
//! and ReadTransaction operation machines, the position read machine, their
//! task handles and the declared
//! request, answer, transport and result-class types. Timeout, retry and
//! backoff scheduling stay in the Host outside every task machine.
//!
//! Only the task machines, task handles and declared boundary types are
//! public; exchange internals stay private:
//!
//! ```compile_fail
//! use uniclaviger_rpc::exchange::ReadAccountTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_rpc::exchange::run_read_account;
//! ```

//! ```compile_fail
//! use uniclaviger_rpc::exchange::ReadBatchTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_rpc::ReadAccountOutcome::failure;
//! ```
//!
//! Private handle fields cannot be constructed from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_rpc::{ReadAccountTask, RpcTransport};
//!
//! fn main(transport: &dyn RpcTransport) {
//!     let _ = ReadAccountTask { transport };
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

/// Operation task state machines and result classes.
pub mod task;

use serde::{Deserialize, Serialize};
use uniclaviger_data::position::PositionBatchInput;
use uniclaviger_data::shapes::{AccountFilter, AccountId, Slot};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_kernel::data;

pub use exchange::{
    CheckNetworkOutcome, CheckNetworkTask, ReadAccountOutcome, ReadAccountTask, ReadBatchOutcome,
    ReadBatchTask, ReadTransactionOutcome, ReadTransactionTask, ScanAccountsOutcome,
    ScanAccountsTask,
};
pub use position_read::{
    PositionReadBatchEntry, PositionReadEndpoint, PositionReadError, PositionReadOutcome,
    PositionReadRequest, PositionReadTask,
};
pub use task::{
    CheckNetworkResultClass, PositionReadResultClass, ReadAccountResultClass, ReadBatchResultClass,
    ReadTransactionResultClass, ScanAccountsResultClass, check_network_flow, position_read_flow,
    read_account_flow, read_batch_flow, read_transaction_flow, scan_accounts_flow,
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
    /// Input to one ReadAccount operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReadAccountRequest {
        pub url: String,
        pub address: AccountId,
        pub confirmed: bool,
    }
}

data! {
    /// Input to one ReadBatch single-batch account operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReadBatchRequest {
        pub url: String,
        pub input: PositionBatchInput,
    }
}

data! {
    /// Input to one CheckNetwork operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CheckNetworkRequest {
        pub url: String,
    }
}

data! {
    /// Input to one ReadTransaction operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReadTransactionRequest {
        pub url: String,
        pub signature: SignatureBytes,
    }
}

/// One instruction position decoded from a transaction message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTransactionInstruction {
    pub program_id_index: u64,
    pub accounts: Vec<Option<u64>>,
}

/// One transaction observation decoded by the ReadTransaction operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTransaction {
    pub slot: Option<Slot>,
    pub failed: bool,
    pub account_keys: Vec<String>,
    pub instructions: Vec<ReadTransactionInstruction>,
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

/// Typed read failure classification owned by the ReadAccount operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadAccountError {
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
    JsonRpcRateLimited,
    ServerFailed,
    PaginationInterrupted,
    Truncated,
    SlotMissing,
    MalformedResponse,
}

/// Typed batch failure classification owned by the ReadBatch operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadBatchError {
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
    SlotMissing,
    SlotBelowFloor,
    AccountMismatch,
    BatchLimitExceeded,
    DataLimitExceeded,
    MalformedResponse,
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

/// Typed network-check failure classification owned by CheckNetwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckNetworkError {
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
    GenesisHashInvalid,
    NetworkMismatch,
    MalformedResponse,
}

/// Typed transaction-read failure classification owned by ReadTransaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadTransactionError {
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
    MetadataUnavailable,
    MessageUnavailable,
    MalformedResponse,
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
