//! Solana JSON-RPC transaction-submit plugin.
//!
//! Wraps the single ReadBlockhash operation (`getLatestBlockhash`), the single
//! QuoteFee operation (`getFeeForMessage`), the single QuoteRent operation
//! (`getMinimumBalanceForRentExemption`), the single Simulate operation
//! (`simulateTransaction`) and the remaining `sendTransaction`,
//! `getSignatureStatuses` and `getBlockHeight` calls behind an injected
//! [`SolanaRpcTransport`]. The plugin is mainnet-only (other networks issue
//! zero requests), never sleeps, retries, polls or backs off, and only sends
//! the exact frozen `SignedTransaction` bytes it is given.
//!
//! Wire, JSON and classification helpers stay crate private:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::rpc::SolanaRpcTransport;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::rpc::submit_frozen_bytes;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::rpc::encode_request;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::rpc::parse_simulation;
//! ```
//!
//! Private handle fields cannot be constructed from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{TxSubmitTask, TxSubmitConfig};
//! fn main(transport: &dyn uniclaviger_tx_submit::SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = TxSubmitTask { transport, config, frozen: None };
//! }
//! ```
//!
//! The v2 position RPC module is private; only its task type and declared
//! result shapes are re-exported:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::position::PositionRpcTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{PositionRpcTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = PositionRpcTask { transport, config, frozen: None };
//! }
//! ```

//! ReadBlockhash keeps its handle fields private and is the only blockhash
//! entry; the old default-context methods are gone:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{ReadBlockhashTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = ReadBlockhashTask { transport, config };
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{SolanaRpcTransport, TxSubmitConfig, TxSubmitTask};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = TxSubmitTask::new(transport, config).get_latest_blockhash();
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{PositionRpcTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = PositionRpcTask::new(transport, config).get_latest_blockhash_at(
//!         uniclaviger_data::shapes::Slot(1),
//!     );
//! }
//! ```

//! QuoteFee and QuoteRent each keep their handle fields private and are the
//! only fee/rent quote entries; the old duplicate quote methods are gone:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{QuoteFeeTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = QuoteFeeTask { transport, config };
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{QuoteRentTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = QuoteRentTask { transport, config };
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{SolanaRpcTransport, TxSubmitConfig, TxSubmitTask};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = TxSubmitTask::new(transport, config).get_fee_for_message;
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{SolanaRpcTransport, TxSubmitConfig, TxSubmitTask};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = TxSubmitTask::new(transport, config).get_minimum_balance_for_rent_exemption;
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{PositionRpcTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = PositionRpcTask::new(transport, config).quote_position_fee_at;
//! }
//! ```

//! Simulate keeps its handle fields private and is the only simulation entry;
//! the old duplicate simulation methods are gone:
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{SimulateTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = SimulateTask { transport, config };
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{SolanaRpcTransport, TxSubmitConfig, TxSubmitTask};
//! use uniclaviger_data::write::UnsignedMessage;
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig, message: &UnsignedMessage) {
//!     let _ = TxSubmitTask::new(transport, config).simulate_transaction(message);
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_tx_submit::{PositionRpcTask, SolanaRpcTransport, TxSubmitConfig};
//! fn main(transport: &dyn SolanaRpcTransport, config: &TxSubmitConfig) {
//!     let _ = PositionRpcTask::new(transport, config).simulate_position_transaction_at;
//! }
//! ```
//!
use uniclaviger_component_task_contract::contracts::{
    CheckSignatureStatusTask, SubmitTransactionTask, TaskContract, TaskKind,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Network, SafeError, SafeErrorCode, Slot, WalletAddress};
use uniclaviger_data::write::{SignatureBytes, SignedTransaction, WriteErrorCode};

mod position;
mod rpc;

#[cfg(test)]
mod tests;

pub use position::PositionRpcTask;

/// Public RPC transaction-submit task machine and outcome shapes.
pub mod task;

pub use task::{
    QuerySignatureOutcome, QuerySignatureTask, QuoteFeeOutcome, QuoteFeeRequest, QuoteFeeTask,
    QuoteRentOutcome, QuoteRentRequest, QuoteRentTask, ReadBlockhashOutcome, ReadBlockhashRequest,
    ReadBlockhashTask, SendFrozenOutcome, SendFrozenTask, SimulateOutcome, SimulateRequest,
    SimulateTask, SimulationDiagnostic, TxSubmitOutcome, TxSubmitResultClass, query_signature_flow,
    quote_fee_flow, quote_rent_flow, read_blockhash_flow, send_frozen_flow, simulate_flow,
    tx_submit_flow,
};

/// T1 task-contract kind bindings for Host wiring.
pub const SUBMIT_TRANSACTION_TASK_KIND: TaskKind = <SubmitTransactionTask as TaskContract>::KIND;
/// T1 task-contract kind bindings for Host wiring.
pub const CHECK_SIGNATURE_STATUS_TASK_KIND: TaskKind =
    <CheckSignatureStatusTask as TaskContract>::KIND;

/// Commitment level sent explicitly on every RPC request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Commitment {
    Processed,
    Confirmed,
    Finalized,
}

impl Commitment {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Processed => "processed",
            Self::Confirmed => "confirmed",
            Self::Finalized => "finalized",
        }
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
    ConnectionReset,
}

/// Injected JSON-RPC HTTP transport; production wiring supplies the concrete
/// client. The plugin never opens a socket itself.
pub trait SolanaRpcTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError>;
}

impl<T: SolanaRpcTransport + ?Sized> SolanaRpcTransport for &T {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        (**self).post(request)
    }
}

/// RPC endpoint configuration. Construction allows any network so callers can
/// verify the mainnet-only zero-request behaviour; every task method refuses a
/// non-mainnet network before dispatching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxSubmitConfig {
    network: Network,
    rpc_url: String,
    commitment: Commitment,
}

impl TxSubmitConfig {
    pub fn new(
        network: Network,
        rpc_url: impl Into<String>,
        commitment: Commitment,
    ) -> Result<Self, SafeError> {
        let rpc_url = rpc_url.into();
        if rpc_url.is_empty()
            || rpc_url.len() > 2048
            || rpc_url.chars().any(char::is_whitespace)
            || !(rpc_url.starts_with("http://") || rpc_url.starts_with("https://"))
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid rpc endpoint",
            ));
        }
        Ok(Self {
            network,
            rpc_url,
            commitment,
        })
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }

    pub fn commitment(&self) -> Commitment {
        self.commitment
    }
}

/// Fixed RPC failure classes. No variant carries raw RPC text or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TxSubmitError {
    UnsupportedNetwork,
    InvalidRequest,
    Timeout,
    ConnectionFailed,
    ConnectionReset,
    RateLimited,
    ServerError,
    HttpRejected { status: u16 },
    JsonRpcError { code: i64 },
    MalformedResponse,
    BlockhashExpired,
    FeeUnavailable,
    FeeExceeded,
    RentExceeded,
    ResendMismatch,
    RetryLimitExceeded,
    SignatureMismatch,
}

impl TxSubmitError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedNetwork => "UnsupportedNetwork",
            Self::InvalidRequest => "InvalidRequest",
            Self::Timeout => "Timeout",
            Self::ConnectionFailed => "ConnectionFailed",
            Self::ConnectionReset => "ConnectionReset",
            Self::RateLimited => "RateLimited",
            Self::ServerError => "ServerError",
            Self::HttpRejected { .. } => "HttpRejected",
            Self::JsonRpcError { .. } => "JsonRpcError",
            Self::MalformedResponse => "MalformedResponse",
            Self::BlockhashExpired => "BlockhashExpired",
            Self::FeeUnavailable => "FeeUnavailable",
            Self::FeeExceeded => "FeeExceeded",
            Self::RentExceeded => "RentExceeded",
            Self::ResendMismatch => "ResendMismatch",
            Self::RetryLimitExceeded => "RetryLimitExceeded",
            Self::SignatureMismatch => "SignatureMismatch",
        }
    }

    pub const fn write_error_code(self) -> WriteErrorCode {
        match self {
            Self::UnsupportedNetwork => WriteErrorCode::UnsupportedNetwork,
            Self::BlockhashExpired => WriteErrorCode::BlockhashExpired,
            Self::SignatureMismatch => WriteErrorCode::SignerIdentityMismatch,
            Self::InvalidRequest | Self::ResendMismatch | Self::FeeUnavailable => {
                WriteErrorCode::ContractViolation
            }
            Self::FeeExceeded | Self::RentExceeded => WriteErrorCode::BoundsExceeded,
            Self::RetryLimitExceeded => WriteErrorCode::SubmitUnknown,
            Self::Timeout
            | Self::ConnectionFailed
            | Self::ConnectionReset
            | Self::RateLimited
            | Self::ServerError
            | Self::HttpRejected { .. }
            | Self::JsonRpcError { .. }
            | Self::MalformedResponse => WriteErrorCode::SubmitUnknown,
        }
    }

    pub(crate) fn into_process_result<T>(self) -> ProcessResult<T> {
        let code = match self {
            Self::UnsupportedNetwork => SafeErrorCode::UnsupportedSource,
            Self::Timeout => SafeErrorCode::TimedOut,
            Self::InvalidRequest
            | Self::ResendMismatch
            | Self::FeeExceeded
            | Self::RentExceeded
            | Self::RetryLimitExceeded => SafeErrorCode::InvalidInput,
            _ => SafeErrorCode::SourceFailed,
        };
        ProcessResult::Failed(SafeError::new(code, self.as_str()))
    }
}

impl std::fmt::Display for TxSubmitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for TxSubmitError {}

/// Latest blockhash answer with its context slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blockhash {
    pub blockhash: String,
    pub last_valid_block_height: u64,
    pub context_slot: Slot,
}

/// Classified `sendTransaction` answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Accepted { signature: SignatureBytes },
    DuplicateAccepted { signature: SignatureBytes },
    Rejected { code: WriteErrorCode },
}

/// One signature status entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureStatus {
    Processed {
        slot: Slot,
        confirmations: Option<u64>,
    },
    Confirmed {
        slot: Slot,
        confirmations: Option<u64>,
    },
    Finalized {
        slot: Slot,
        confirmations: Option<u64>,
    },
    Failed {
        slot: Slot,
        error: WriteErrorCode,
    },
    NotFound,
    Unknown {
        slot: Option<Slot>,
    },
}

/// Batched signature status answer preserving input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureStatuses {
    pub context_slot: Slot,
    pub statuses: Vec<SignatureStatus>,
}

/// Rent exemption quote for one account size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RentExemption {
    pub bytes: u32,
    pub lamports: u64,
}

/// Fee quote for one unsigned message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeeQuote {
    pub lamports: u64,
    pub context_slot: Slot,
}

/// Wallet lamport balance with the context slot that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalletBalance {
    pub lamports: u64,
    pub context_slot: Slot,
}

/// RPC transaction-submit task handle over an injected transport.
pub struct TxSubmitTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
    frozen: Option<SignedTransaction>,
}

impl<'a> TxSubmitTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self {
            transport,
            config,
            frozen: None,
        }
    }

    pub fn send_transaction(&mut self, signed: &SignedTransaction) -> TxSubmitOutcome<SendOutcome> {
        self.send_internal(signed, false)
    }

    /// Resend the exact frozen signed transaction recorded by this task. Any
    /// different bytes are rejected locally with zero transport requests.
    pub fn resend_same_bytes(
        &mut self,
        signed: &SignedTransaction,
    ) -> TxSubmitOutcome<SendOutcome> {
        self.send_internal(signed, true)
    }

    fn send_internal(
        &mut self,
        signed: &SignedTransaction,
        require_frozen: bool,
    ) -> TxSubmitOutcome<SendOutcome> {
        if self.config.network() != Network::MainnetBeta {
            return rpc::unsupported_outcome();
        }
        if require_frozen {
            if self.frozen.as_ref() != Some(signed) {
                return rpc::local_failure(TxSubmitError::ResendMismatch);
            }
        } else {
            match &self.frozen {
                Some(frozen) if frozen != signed => {
                    return rpc::local_failure(TxSubmitError::ResendMismatch);
                }
                None => self.frozen = Some(signed.clone()),
                Some(_) => {}
            }
        }
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let signed_for_build = signed.clone();
        let signed_for_parse = signed.clone();
        rpc::call_send(
            transport,
            config,
            move || {
                Ok((
                    "sendTransaction",
                    rpc::send_params(&signed_for_build, commitment),
                ))
            },
            move |root| rpc::parse_send(root, &signed_for_parse),
        )
    }

    pub fn get_signature_statuses(
        &self,
        signatures: &[SignatureBytes],
    ) -> TxSubmitOutcome<SignatureStatuses> {
        let transport = self.transport;
        let config = self.config;
        let expected = signatures.len();
        rpc::call(
            transport,
            config,
            move || {
                if signatures.is_empty() || signatures.len() > 256 {
                    return Err(TxSubmitError::InvalidRequest);
                }
                Ok((
                    "getSignatureStatuses",
                    rpc::signature_statuses_params(signatures),
                ))
            },
            move |root| rpc::parse_signature_statuses(root, expected),
        )
    }

    pub fn get_block_height(&self) -> TxSubmitOutcome<u64> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        rpc::call(
            transport,
            config,
            move || Ok(("getBlockHeight", rpc::block_height_params(commitment))),
            rpc::parse_block_height,
        )
    }

    pub fn get_balance(&self, wallet: &WalletAddress) -> TxSubmitOutcome<WalletBalance> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        rpc::call(
            transport,
            config,
            move || Ok(("getBalance", rpc::balance_params(wallet, commitment))),
            rpc::parse_balance,
        )
    }
}
