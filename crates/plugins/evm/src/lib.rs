//! EVM chain plugin for the CCTP V2 bridge.
//!
//! The plugin exposes two immutable, non-interchangeable EVM profiles
//! (Ethereum Mainnet and Arbitrum One), each with its own chain id, CCTP
//! domain, native USDC address, TokenMessengerV2/MessageTransmitterV2
//! addresses, spender allowlist and endpoint policy metadata. The CLI grammar
//! and Host runtime select one endpoint per network; this adapter only
//! validates that received endpoint, binds it to the immutable profile and
//! rejects interchange between networks. It owns only EVM ABI/calldata,
//! allowance decisions, nonce and gas/fee bounds, receipt and event
//! extraction, EIP-1559 transaction encoding/decoding and one fixed-order RPC
//! task over an injected transport.
//!
//! It never opens a socket, reads environment variables or files, sleeps,
//! retries, polls, holds private keys, signs, reads Solana settings, supports
//! arbitrary contract calls, EVM-to-EVM routes, other assets or infinite
//! approvals, and never revokes an allowance. It returns only typed result
//! classes, never a control retryable decision; the Host retry table selects
//! retry versus stop.
//!
//! ABI/wire helpers stay crate-private; only the profiles, closed operation
//! machines (including BuildApproval/BuildBurn/BuildReceive/ValidateAsset/
//! ValidateSpender/ValidateCall, DecodeAbiBytes, EncodeTransaction/
//! DecodeTransaction/VerifyAndFreeze/VerifySignature, ExtractDeposit/ExtractBurn/ExtractReceive/
//! ExtractBurnCandidates/ExtractApproval, ParseReceipt and ReadReceipt), receipt/
//! event types and the RPC task are exported:
//!
//! ```compile_fail
//! use uniclaviger_evm::calldata::encode_deposit_for_burn;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_evm::encode::rlp_encode;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_evm::task::dispatch;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_evm::EvmProfile;
//! let _ = EvmProfile::ethereum_mainnet();
//! let _ = EvmProfile {
//!     chain: unreachable!(),
//!     chain_id: 1,
//! };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_evm::EvmError;
//! let _ = EvmError::RateLimited.retryable();
//! ```

mod allowance;
mod calldata;
mod encode;
mod endpoint;
mod event;
mod nonce_gas;
mod profile;
mod receipt;
/// EVM RPC task state machine, result classes and profile-bound task handle.
pub mod task;
mod usdc;

use std::fmt;

pub use allowance::{
    AllowanceObservation, DecideApprovalInput, DecideApprovalOutcome, DecideApprovalTask,
    ResidualAllowance, decide_approval_flow, report_residual_allowance,
};
pub use calldata::{
    BuildApprovalInput, BuildApprovalOutcome, BuildApprovalTask, BuildBurnInput, BuildBurnOutcome,
    BuildBurnTask, BuildReceiveInput, BuildReceiveOutcome, BuildReceiveTask, EvmCall, EvmU256,
    ValidateCallInput, ValidateCallOutcome, ValidateCallTask, ValidateSpenderInput,
    ValidateSpenderOutcome, ValidateSpenderTask, build_approval_flow, build_burn_flow,
    build_receive_flow, validate_call_flow, validate_spender_flow,
};
pub use encode::{
    AccessListEntry, DecodeTransactionInput, DecodeTransactionOutcome, DecodeTransactionTask,
    DecodedEvmTransaction, EncodeTransactionInput, EncodeTransactionOutcome, EncodeTransactionTask,
    EncodedEvmTransaction, EvmTransaction, FrozenEvmTransaction, VerifyAndFreezeInput,
    VerifyAndFreezeOutcome, VerifyAndFreezeTask, VerifySignatureInput, VerifySignatureOutcome,
    VerifySignatureTask, decode_transaction_flow, encode_transaction_flow, keccak256,
    keccak256_hex, verify_and_freeze_flow, verify_signature_flow,
};
pub use endpoint::{
    EndpointPolicyMetadata, ResolvedEndpoint, resolve_endpoint, verify_endpoint_policy,
};
pub use event::{
    BurnMessageCandidate, BurnMessageEvent, DEPOSIT_FOR_BURN_TOPIC, DecodeAbiBytesOutcome,
    DecodeAbiBytesTask, DepositForBurnEvent, EvmApprovalEvent, ExtractApprovalInput,
    ExtractApprovalOutcome, ExtractApprovalTask, ExtractBurnCandidatesInput,
    ExtractBurnCandidatesOutcome, ExtractBurnCandidatesTask, ExtractBurnInput, ExtractBurnOutcome,
    ExtractBurnTask, ExtractDepositInput, ExtractDepositOutcome, ExtractDepositTask,
    ExtractReceiveInput, ExtractReceiveOutcome, ExtractReceiveTask, MESSAGE_RECEIVED_TOPIC,
    MESSAGE_SENT_TOPIC, MessageReceivedEvent, decode_abi_bytes_flow, extract_approval_flow,
    extract_burn_candidates_flow, extract_burn_flow, extract_deposit_flow, extract_receive_flow,
};
pub use nonce_gas::{EvmFeeBound, EvmFeeQuote};
pub use profile::{ContractRole, EvmProfile};
pub use receipt::{
    EvmLog, EvmReceipt, ParseReceiptInput, ParseReceiptOutcome, ParseReceiptTask, ReceiptStatus,
    parse_receipt_flow,
};
pub use task::{
    EstimateGasOutcome, EstimateGasTask, EvmOutcome, EvmOutcomeDiagnostics, EvmProgress,
    EvmResultClass, EvmTask,
    ReadAllowanceOutcome, ReadAllowanceTask, ReadFeeQuoteOutcome, ReadFeeQuoteTask,
    ReadNonceOutcome, ReadNonceTask, ReadReceiptOutcome, ReadReceiptTask, SubmitRawOutcome,
    SubmitRawTask, VerifyNetworkOutcome, VerifyNetworkTask, estimate_gas_flow, evm_rpc_flow,
    read_allowance_flow, read_fee_quote_flow, read_nonce_flow, read_receipt_flow, submit_raw_flow,
    verify_network_flow,
};
pub use usdc::{ValidateAssetInput, ValidateAssetOutcome, ValidateAssetTask, validate_asset_flow};

/// Fixed EVM plugin error codes. No variant carries raw input, endpoint
/// credentials, transaction bytes or secret material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvmError {
    UnsupportedNetwork,
    InvalidRequest,
    ProfileMismatch,
    EndpointRejected,
    EndpointProfileMismatch,
    EndpointSourceNotAllowed,
    WrongNetwork,
    WrongAsset,
    SpenderNotAllowed,
    InfiniteApprovalNotAllowed,
    InvalidAllowance,
    RateLimited,
    ServerError,
    TimedOut,
    ConnectionFailed,
    ConnectionReset,
    HttpRejected { status: u16 },
    JsonRpcError { code: i64 },
    MalformedResponse,
    Refused,
    FeeUnavailable,
    FeeBoundExceeded,
    GasEstimateUnavailable,
    NonceUnavailable,
    UnsupportedCall,
    InvalidCalldata,
    InvalidSignature,
    DecodeFailed,
    TransactionMismatch,
    ReceiptNotFound,
    ReceiptReverted,
    EventNotFound,
    EventMismatch,
    MultipleEvents,
    Failed,
}

impl EvmError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedNetwork => "UnsupportedNetwork",
            Self::InvalidRequest => "InvalidRequest",
            Self::ProfileMismatch => "ProfileMismatch",
            Self::EndpointRejected => "EndpointRejected",
            Self::EndpointProfileMismatch => "EndpointProfileMismatch",
            Self::EndpointSourceNotAllowed => "EndpointSourceNotAllowed",
            Self::WrongNetwork => "WrongNetwork",
            Self::WrongAsset => "WrongAsset",
            Self::SpenderNotAllowed => "SpenderNotAllowed",
            Self::InfiniteApprovalNotAllowed => "InfiniteApprovalNotAllowed",
            Self::InvalidAllowance => "InvalidAllowance",
            Self::RateLimited => "RateLimited",
            Self::ServerError => "ServerError",
            Self::TimedOut => "TimedOut",
            Self::ConnectionFailed => "ConnectionFailed",
            Self::ConnectionReset => "ConnectionReset",
            Self::HttpRejected { .. } => "HttpRejected",
            Self::JsonRpcError { .. } => "JsonRpcError",
            Self::MalformedResponse => "MalformedResponse",
            Self::Refused => "Refused",
            Self::FeeUnavailable => "FeeUnavailable",
            Self::FeeBoundExceeded => "FeeBoundExceeded",
            Self::GasEstimateUnavailable => "GasEstimateUnavailable",
            Self::NonceUnavailable => "NonceUnavailable",
            Self::UnsupportedCall => "UnsupportedCall",
            Self::InvalidCalldata => "InvalidCalldata",
            Self::InvalidSignature => "InvalidSignature",
            Self::DecodeFailed => "DecodeFailed",
            Self::TransactionMismatch => "TransactionMismatch",
            Self::ReceiptNotFound => "ReceiptNotFound",
            Self::ReceiptReverted => "ReceiptReverted",
            Self::EventNotFound => "EventNotFound",
            Self::EventMismatch => "EventMismatch",
            Self::MultipleEvents => "MultipleEvents",
            Self::Failed => "Failed",
        }
    }
}

impl fmt::Display for EvmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedNetwork => "unsupported EVM network or route",
            Self::InvalidRequest => "invalid EVM request",
            Self::ProfileMismatch => "EVM profile binding does not match",
            Self::EndpointRejected => "invalid EVM RPC endpoint",
            Self::EndpointProfileMismatch => "endpoint does not belong to this EVM profile",
            Self::EndpointSourceNotAllowed => "endpoint source is not allowed for this EVM profile",
            Self::WrongNetwork => "RPC chain id does not match the EVM profile",
            Self::WrongAsset => "token is not the profile native USDC asset",
            Self::SpenderNotAllowed => "spender is not the designated CCTP spender",
            Self::InfiniteApprovalNotAllowed => "infinite token approval is not allowed",
            Self::InvalidAllowance => "token allowance response is invalid",
            Self::RateLimited => "RPC endpoint is rate limited",
            Self::ServerError => "RPC endpoint returned a server error",
            Self::TimedOut => "RPC request timed out",
            Self::ConnectionFailed => "RPC connection failed",
            Self::ConnectionReset => "RPC connection was reset",
            Self::HttpRejected { .. } => "RPC endpoint rejected the HTTP request",
            Self::JsonRpcError { .. } => "RPC endpoint returned a JSON-RPC error",
            Self::MalformedResponse => "RPC response is malformed",
            Self::Refused => "RPC request was refused",
            Self::FeeUnavailable => "EVM fee data is unavailable",
            Self::FeeBoundExceeded => "EVM gas fee exceeds the bound",
            Self::GasEstimateUnavailable => "EVM gas estimate is unavailable",
            Self::NonceUnavailable => "EVM account nonce is unavailable",
            Self::UnsupportedCall => "contract call is not an allowed bridge call",
            Self::InvalidCalldata => "EVM calldata is invalid",
            Self::InvalidSignature => "EVM signature encoding is invalid",
            Self::DecodeFailed => "EVM transaction bytes cannot be decoded",
            Self::TransactionMismatch => "transaction identity does not match the expected value",
            Self::ReceiptNotFound => "transaction receipt is not yet available",
            Self::ReceiptReverted => "transaction receipt reports a reverted call",
            Self::EventNotFound => "required receipt event was not found",
            Self::EventMismatch => "receipt event does not match the profile or message",
            Self::MultipleEvents => "receipt contains multiple matching events",
            Self::Failed => "EVM operation failed",
        })
    }
}

impl std::error::Error for EvmError {}

/// Bounded structured detail from one EVM JSON-RPC or HTTP failure. Values
/// are capped and never include endpoint credentials; Host layers sanitize
/// and redact before projecting outward diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EvmErrorDetail {
    pub rpc_code: Option<i64>,
    pub http_status: Option<u16>,
    pub message: Option<String>,
    pub data: Option<String>,
}

/// One outbound JSON-RPC HTTP POST issued through the injected transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmHttpRequest {
    pub url: String,
    pub body: String,
}

/// One raw HTTP response returned by an EVM RPC transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmHttpResponse {
    pub status: u16,
    pub body: String,
}

/// Transport-level failure classes kept free of third-party client types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvmTransportError {
    Timeout,
    ConnectionFailed,
    ConnectionReset,
}

/// Injected JSON-RPC HTTP transport; production wiring supplies the concrete
/// client. The plugin never opens a socket itself.
pub trait EvmRpcTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError>;
}

impl<T: EvmRpcTransport + ?Sized> EvmRpcTransport for &T {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        (**self).post(request)
    }
}
