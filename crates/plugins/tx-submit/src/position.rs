//! Named v2 position RPC task over one injected endpoint.
//!
//! Every method runs through the single configured endpoint and issues at most
//! one transport POST per call. The task never sleeps, polls, backs off or lets
//! the transport retry implicitly. Each send adapter call accepts only one
//! already-authorized frozen signed transaction; retry/resend budgets,
//! pre-sign rebuild budgets and signature delivery classification belong to the
//! Host PositionDelivery table.
//! All wire encoding and response parsing stays in the private `rpc` module.

use uniclaviger_data::position::{
    MAX_NETWORK_FEE_LAMPORTS, MAX_RENT_LAMPORTS, PositionAccountSnapshot, PositionError,
    PositionFailure, PositionTaskResult, SimulationReceipt,
};
use uniclaviger_data::shapes::{Slot, WalletAddress};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
};

use crate::rpc;
use crate::task::{
    QuoteFeeOutcome, QuoteFeeRequest, QuoteRentOutcome, QuoteRentRequest, ReadBlockhashOutcome,
    SimulateOutcome, SimulateRequest, TxSubmitOutcome, simulate_flow,
};
use crate::{
    Blockhash, SendOutcome, SignatureStatuses, SolanaRpcTransport, TxSubmitConfig, TxSubmitError,
    TxSubmitTask, WalletBalance,
};

fn position_error(error: TxSubmitError) -> PositionError {
    match error {
        TxSubmitError::FeeExceeded => PositionError::FeeExceeded,
        TxSubmitError::FeeUnavailable => PositionError::FeeUnavailable,
        TxSubmitError::UnsupportedNetwork => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::UnsupportedNetwork)
        }
        TxSubmitError::InvalidRequest => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::ContractViolation)
        }
        TxSubmitError::RentExceeded => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::BoundsExceeded)
        }
        TxSubmitError::BlockhashExpired => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::BlockhashExpired)
        }
        TxSubmitError::SignatureMismatch => PositionError::from_write(
            uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch,
        ),
        TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::RateLimited
        | TxSubmitError::ServerError
        | TxSubmitError::HttpRejected { .. }
        | TxSubmitError::JsonRpcError { .. }
        | TxSubmitError::MalformedResponse => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::SimulationFailed)
        }
        TxSubmitError::ResendMismatch => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::ContractViolation)
        }
        TxSubmitError::RetryLimitExceeded => {
            PositionError::from_write(uniclaviger_data::write::WriteErrorCode::SubmitUnknown)
        }
    }
}

fn position_failure(error: TxSubmitError) -> PositionFailure {
    PositionFailure::new(position_error(error))
}

impl ReadBlockhashOutcome {
    /// Convert one typed ReadBlockhash answer into the position-shaped result
    /// using the operation's own unchanged error classification. Host callers
    /// never re-map or guess blockhash errors.
    pub fn into_position_result(self) -> PositionTaskResult<Blockhash> {
        match self.into_result() {
            Ok(value) => PositionTaskResult::Completed(value),
            Err(error) => PositionTaskResult::Failed(position_failure(error)),
        }
    }
}
impl QuoteFeeRequest {
    /// Generic fee quote request: no lamport bound (bridge/raw quote path).
    pub fn new(message: UnsignedMessage, min_context_slot: Option<Slot>) -> Self {
        Self {
            message,
            min_context_slot,
            max_lamports: None,
        }
    }

    /// Position fee quote request carrying the unchanged 5,000 lamport bound.
    pub fn position(message: UnsignedMessage, min_context_slot: Option<Slot>) -> Self {
        Self {
            message,
            min_context_slot,
            max_lamports: Some(MAX_NETWORK_FEE_LAMPORTS),
        }
    }
}

impl QuoteRentRequest {
    /// Generic rent quote request: no lamport bound (bridge/raw quote path).
    pub fn new(bytes: u32) -> Self {
        Self {
            bytes,
            min_context_slot: None,
            max_lamports: None,
        }
    }

    /// Position rent quote request carrying the unchanged 10,000,000 lamport
    /// bound.
    pub fn position(bytes: u32) -> Self {
        Self {
            bytes,
            min_context_slot: None,
            max_lamports: Some(MAX_RENT_LAMPORTS),
        }
    }
}

impl QuoteFeeOutcome {
    /// Convert one typed QuoteFee answer into the position-shaped result using
    /// the operation's own unchanged error classification. Host callers never
    /// re-map or guess fee errors.
    pub fn into_position_result(self) -> PositionTaskResult<u64> {
        match self.into_result() {
            Ok(quote) => PositionTaskResult::Completed(quote.lamports),
            Err(error) => PositionTaskResult::Failed(position_failure(error)),
        }
    }
}

impl QuoteRentOutcome {
    /// Convert one typed QuoteRent answer into the position-shaped result using
    /// the operation's own unchanged error classification. Host callers never
    /// re-map or guess rent errors.
    pub fn into_position_result(self) -> PositionTaskResult<u64> {
        match self.into_result() {
            Ok(rent) => PositionTaskResult::Completed(rent.lamports),
            Err(error) => PositionTaskResult::Failed(position_failure(error)),
        }
    }
}

impl SimulateRequest {
    /// Generic simulation request: compiled message plus its digest, no
    /// required post accounts and no explicit context floor (bridge path).
    pub fn new(message: UnsignedMessage, message_digest: MessageDigest) -> Self {
        Self {
            message,
            message_digest,
            before_accounts: Vec::new(),
            min_context_slot: None,
        }
    }

    /// Position simulation request carrying the compiled message, its bound
    /// digest, the before snapshots for required post accounts and the explicit
    /// context floor (when supplied, a response below the floor is
    /// ContextTooOld and explicit post account closures are preserved).
    pub fn position(
        message: UnsignedMessage,
        message_digest: MessageDigest,
        before_accounts: Vec<PositionAccountSnapshot>,
        min_context_slot: Option<Slot>,
    ) -> Self {
        Self {
            message,
            message_digest,
            before_accounts,
            min_context_slot,
        }
    }
}

impl SimulateOutcome {
    /// Convert one typed Simulate answer into the position-shaped result using
    /// the operation's own unchanged failure classification. A passed Receipt
    /// returns its bound receipt; ProgramRejected returns the unchanged write
    /// error code; every chain/context failure uses the unchanged position map.
    pub fn into_position_result(self) -> PositionTaskResult<SimulationReceipt> {
        match self.terminal {
            simulate_flow::State::Receipt => match self.receipt {
                Some(receipt) => PositionTaskResult::Completed(receipt),
                None => {
                    PositionTaskResult::Failed(position_failure(TxSubmitError::MalformedResponse))
                }
            },
            simulate_flow::State::ProgramRejected => match self.simulation {
                Some(SimulationOutcome::Failed { error, .. }) => PositionTaskResult::Failed(
                    PositionFailure::new(PositionError::from_write(error)),
                ),
                _ => PositionTaskResult::Failed(position_failure(TxSubmitError::MalformedResponse)),
            },
            simulate_flow::State::ContextTooOld | simulate_flow::State::ChainFailed => {
                match self.error {
                    Some(error) => PositionTaskResult::Failed(position_failure(error)),
                    None => PositionTaskResult::Failed(position_failure(
                        TxSubmitError::MalformedResponse,
                    )),
                }
            }
            _ => PositionTaskResult::Failed(position_failure(TxSubmitError::MalformedResponse)),
        }
    }
}

/// Named v2 position RPC task bound to one immutable endpoint configuration.
pub struct PositionRpcTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> PositionRpcTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    pub fn config(&self) -> &TxSubmitConfig {
        self.config
    }

    pub fn get_balance(&self, wallet: &WalletAddress) -> TxSubmitOutcome<WalletBalance> {
        TxSubmitTask::new(self.transport, self.config).get_balance(wallet)
    }

    pub fn get_block_height(&self) -> TxSubmitOutcome<u64> {
        TxSubmitTask::new(self.transport, self.config).get_block_height()
    }

    /// Single-shot send adapter: transmits the one authorized frozen signed
    /// transaction exactly once. No resend state, budget or changed-bytes
    /// policy lives in the plugin; Host PositionDelivery authorizes each call.
    pub fn send_frozen_transaction(
        &self,
        signed: &SignedTransaction,
    ) -> TxSubmitOutcome<SendOutcome> {
        self.post_send(signed)
    }

    fn post_send(&self, signed: &SignedTransaction) -> TxSubmitOutcome<SendOutcome> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let signed_for_request = signed.clone();
        let signed_for_parse = signed.clone();
        rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "sendTransaction",
                    rpc::send_params(&signed_for_request, commitment),
                ))
            },
            move |root| rpc::parse_send(root, &signed_for_parse),
        )
    }

    pub fn get_signature_statuses(
        &self,
        signatures: &[SignatureBytes],
    ) -> TxSubmitOutcome<SignatureStatuses> {
        TxSubmitTask::new(self.transport, self.config).get_signature_statuses(signatures)
    }
}
