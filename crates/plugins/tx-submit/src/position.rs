//! Named v2 position RPC task over one injected endpoint.
//!
//! Every method runs through the single configured endpoint and issues at most
//! one transport POST per call. The task never sleeps, polls, backs off or lets
//! the transport retry implicitly. Submission freezes one exact signed
//! transaction and allows at most two explicit same-bytes resends after the
//! initial attempt. All wire encoding and response parsing stays in the private
//! `rpc` module.

use uniclaviger_data::position::{
    MAX_NETWORK_FEE_LAMPORTS, MAX_RENT_LAMPORTS, PositionAccountSnapshot, PositionError,
    PositionFailure, PositionStatus, PositionTaskResult, SimulationReceipt,
};
use uniclaviger_data::shapes::{Network, Slot, WalletAddress};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
};

use crate::rpc;
use crate::task::{
    QuoteFeeOutcome, QuoteFeeRequest, QuoteRentOutcome, QuoteRentRequest, ReadBlockhashOutcome,
    SimulateOutcome, SimulateRequest, TxSubmitOutcome, simulate_flow,
};
use crate::{
    Blockhash, SendOutcome, SignatureStatus, SignatureStatuses, SolanaRpcTransport, TxSubmitConfig,
    TxSubmitError, TxSubmitTask, WalletBalance,
};

const MAX_RESENDS: u8 = 2;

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

struct FrozenSubmission {
    signed: SignedTransaction,
    resends: u8,
}

/// Named v2 position RPC task bound to one immutable endpoint configuration.
pub struct PositionRpcTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
    frozen: Option<FrozenSubmission>,
}

impl<'a> PositionRpcTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self {
            transport,
            config,
            frozen: None,
        }
    }

    pub fn config(&self) -> &TxSubmitConfig {
        self.config
    }

    /// Latest context floor from the prepared snapshot batch slot, an optional
    /// selection re-review slot and the compiled blockhash context. A zero slot
    /// is never accepted as a floor.
    pub fn latest_context_floor(
        batch_slot: Slot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<Slot> {
        let review = selection_review_slot.map_or(0, Slot::get);
        if batch_slot.get() == 0 || blockhash_context_slot.get() == 0 {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::from_write(
                uniclaviger_data::write::WriteErrorCode::ContractViolation,
            )));
        }
        if let Some(slot) = selection_review_slot
            && slot.get() == 0
        {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::from_write(
                uniclaviger_data::write::WriteErrorCode::ContractViolation,
            )));
        }
        PositionTaskResult::Completed(Slot(
            batch_slot
                .get()
                .max(review)
                .max(blockhash_context_slot.get()),
        ))
    }

    pub fn get_balance(&self, wallet: &WalletAddress) -> TxSubmitOutcome<WalletBalance> {
        TxSubmitTask::new(self.transport, self.config).get_balance(wallet)
    }

    pub fn get_block_height(&self) -> TxSubmitOutcome<u64> {
        TxSubmitTask::new(self.transport, self.config).get_block_height()
    }

    pub fn send_frozen_transaction(
        &mut self,
        signed: &SignedTransaction,
    ) -> TxSubmitOutcome<SendOutcome> {
        if self.config.network() != Network::MainnetBeta {
            return rpc::unsupported_outcome();
        }
        match &mut self.frozen {
            None => {
                self.frozen = Some(FrozenSubmission {
                    signed: signed.clone(),
                    resends: 0,
                });
            }
            Some(frozen) if frozen.signed != *signed => {
                return rpc::local_failure(TxSubmitError::ResendMismatch);
            }
            Some(frozen) => {
                if frozen.resends >= MAX_RESENDS {
                    return rpc::local_failure(TxSubmitError::RetryLimitExceeded);
                }
                frozen.resends += 1;
            }
        }
        self.post_send(signed)
    }

    pub fn resend_frozen_transaction(
        &mut self,
        signed: &SignedTransaction,
    ) -> TxSubmitOutcome<SendOutcome> {
        if self.config.network() != Network::MainnetBeta {
            return rpc::unsupported_outcome();
        }
        match &mut self.frozen {
            Some(frozen) if frozen.signed == *signed => {
                if frozen.resends >= MAX_RESENDS {
                    return rpc::local_failure(TxSubmitError::RetryLimitExceeded);
                }
                frozen.resends += 1;
            }
            _ => return rpc::local_failure(TxSubmitError::ResendMismatch),
        }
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

    /// Classify one signature status without treating an absent or merely
    /// processed signature as failure; only an explicit on-chain error maps to
    /// `Failed`.
    pub fn check_position_signature_status(
        &self,
        signature: &SignatureBytes,
    ) -> TxSubmitOutcome<PositionStatus> {
        let transport = self.transport;
        let config = self.config;
        let signature = *signature;
        rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "getSignatureStatuses",
                    rpc::signature_statuses_params(&[signature]),
                ))
            },
            move |root| {
                let statuses = rpc::parse_signature_statuses(root, 1)?;
                let status = statuses
                    .statuses
                    .into_iter()
                    .next()
                    .ok_or(TxSubmitError::MalformedResponse)?;
                Ok(classify_position_status(status))
            },
        )
    }
}

fn classify_position_status(status: SignatureStatus) -> PositionStatus {
    match status {
        SignatureStatus::Confirmed { .. } | SignatureStatus::Finalized { .. } => {
            PositionStatus::Confirmed
        }
        SignatureStatus::Failed { .. } => PositionStatus::Failed,
        SignatureStatus::Processed { .. }
        | SignatureStatus::NotFound
        | SignatureStatus::Unknown { .. } => PositionStatus::Unknown,
    }
}
