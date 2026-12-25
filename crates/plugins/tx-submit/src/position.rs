//! Named v2 position RPC task over one injected endpoint.
//!
//! Every method runs through the single configured endpoint and issues at most
//! one transport POST per call. The task never sleeps, polls, backs off or lets
//! the transport retry implicitly. Submission freezes one exact signed
//! transaction and allows at most two explicit same-bytes resends after the
//! initial attempt. All wire encoding and response parsing stays in the private
//! `rpc` module.

use kamino_agent_data::position::{
    MAX_NETWORK_FEE_LAMPORTS, MAX_RENT_LAMPORTS, PositionAccountSnapshot, PositionError,
    PositionFailure, PositionStatus, PositionTaskResult, SimulatedAccountDiff, SimulationReceipt,
};
use kamino_agent_data::shapes::{Network, Slot, WalletAddress};
use kamino_agent_data::write::{MessageDigest, SignatureBytes, SignedTransaction, UnsignedMessage};

use crate::rpc;
use crate::task::TxSubmitOutcome;
use crate::{
    Blockhash, FeeQuote, RentExemption, SendOutcome, SignatureStatus, SignatureStatuses,
    SolanaRpcTransport, TxSubmitConfig, TxSubmitError, TxSubmitTask, WalletBalance,
};

const MAX_RESENDS: u8 = 2;

fn position_error(error: TxSubmitError) -> PositionError {
    match error {
        TxSubmitError::FeeExceeded => PositionError::FeeExceeded,
        TxSubmitError::FeeUnavailable => PositionError::FeeUnavailable,
        TxSubmitError::UnsupportedNetwork => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::UnsupportedNetwork)
        }
        TxSubmitError::InvalidRequest => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::ContractViolation)
        }
        TxSubmitError::RentExceeded => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::BoundsExceeded)
        }
        TxSubmitError::BlockhashExpired => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::BlockhashExpired)
        }
        TxSubmitError::SignatureMismatch => PositionError::from_write(
            kamino_agent_data::write::WriteErrorCode::SignerIdentityMismatch,
        ),
        TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::RateLimited
        | TxSubmitError::ServerError
        | TxSubmitError::HttpRejected { .. }
        | TxSubmitError::JsonRpcError { .. }
        | TxSubmitError::MalformedResponse => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::SimulationFailed)
        }
        TxSubmitError::ResendMismatch => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::ContractViolation)
        }
        TxSubmitError::RetryLimitExceeded => {
            PositionError::from_write(kamino_agent_data::write::WriteErrorCode::SubmitUnknown)
        }
    }
}

fn position_failure(error: TxSubmitError) -> PositionFailure {
    PositionFailure::new(position_error(error))
}

fn position_outcome<T>(outcome: TxSubmitOutcome<T>) -> PositionTaskResult<T> {
    match outcome.into_result() {
        Ok(value) => PositionTaskResult::Completed(value),
        Err(error) => PositionTaskResult::Failed(position_failure(error)),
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

    pub fn get_latest_blockhash(&self) -> TxSubmitOutcome<Blockhash> {
        TxSubmitTask::new(self.transport, self.config).get_latest_blockhash()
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
                kamino_agent_data::write::WriteErrorCode::ContractViolation,
            )));
        }
        if let Some(slot) = selection_review_slot
            && slot.get() == 0
        {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::from_write(
                kamino_agent_data::write::WriteErrorCode::ContractViolation,
            )));
        }
        PositionTaskResult::Completed(Slot(
            batch_slot
                .get()
                .max(review)
                .max(blockhash_context_slot.get()),
        ))
    }

    /// Read the latest blockhash with an explicit minimum context slot and
    /// reject any response whose observed context predates the floor.
    pub fn get_latest_blockhash_at(&self, min_context_slot: Slot) -> PositionTaskResult<Blockhash> {
        if min_context_slot.get() == 0 {
            return PositionTaskResult::Failed(position_failure(TxSubmitError::InvalidRequest));
        }
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let outcome = rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "getLatestBlockhash",
                    rpc::latest_blockhash_params_with_floor(commitment, Some(min_context_slot)),
                ))
            },
            move |root| {
                let blockhash = rpc::parse_latest_blockhash(root)?;
                if blockhash.context_slot.get() < min_context_slot.get() {
                    return Err(TxSubmitError::MalformedResponse);
                }
                Ok(blockhash)
            },
        );
        position_outcome(outcome)
    }

    pub fn get_balance(&self, wallet: &WalletAddress) -> TxSubmitOutcome<WalletBalance> {
        TxSubmitTask::new(self.transport, self.config).get_balance(wallet)
    }

    pub fn get_minimum_balance_for_rent_exemption(
        &self,
        bytes: u32,
    ) -> TxSubmitOutcome<RentExemption> {
        TxSubmitTask::new(self.transport, self.config).get_minimum_balance_for_rent_exemption(bytes)
    }

    /// Query and bound one rent-exemption quote before any signing decision.
    pub fn quote_position_rent(&self, bytes: u32) -> TxSubmitOutcome<u64> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        rpc::call(
            transport,
            config,
            move || {
                if bytes == 0 {
                    return Err(TxSubmitError::InvalidRequest);
                }
                Ok((
                    "getMinimumBalanceForRentExemption",
                    rpc::rent_exemption_params(bytes, commitment),
                ))
            },
            move |root| {
                let quote = rpc::parse_rent_exemption(root, bytes)?;
                if quote.lamports == 0 {
                    return Err(TxSubmitError::MalformedResponse);
                }
                if quote.lamports > MAX_RENT_LAMPORTS {
                    return Err(TxSubmitError::RentExceeded);
                }
                Ok(quote.lamports)
            },
        )
    }

    /// Query the network fee for the exact same v0 message (never the
    /// one-signature simulation envelope) and enforce the lamport bound.
    pub fn quote_position_fee(&self, message: &UnsignedMessage) -> TxSubmitOutcome<u64> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "getFeeForMessage",
                    rpc::fee_for_message_params(message, commitment),
                ))
            },
            move |root| {
                let quote: FeeQuote = rpc::parse_fee_for_message(root)?;
                if quote.lamports > MAX_NETWORK_FEE_LAMPORTS {
                    return Err(TxSubmitError::FeeExceeded);
                }
                Ok(quote.lamports)
            },
        )
    }

    /// Quote the network fee for the exact v0 message with an explicit minimum
    /// context slot and reject any response whose context predates the floor.
    pub fn quote_position_fee_at(
        &self,
        message: &UnsignedMessage,
        min_context_slot: Slot,
    ) -> PositionTaskResult<u64> {
        if min_context_slot.get() == 0 {
            return PositionTaskResult::Failed(position_failure(TxSubmitError::InvalidRequest));
        }
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let outcome = rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "getFeeForMessage",
                    rpc::fee_for_message_params_with_floor(
                        message,
                        commitment,
                        Some(min_context_slot),
                    ),
                ))
            },
            move |root| {
                let quote: FeeQuote = rpc::parse_fee_for_message(root)?;
                if quote.context_slot.get() < min_context_slot.get() {
                    return Err(TxSubmitError::MalformedResponse);
                }
                if quote.lamports > MAX_NETWORK_FEE_LAMPORTS {
                    return Err(TxSubmitError::FeeExceeded);
                }
                Ok(quote.lamports)
            },
        );
        position_outcome(outcome)
    }

    pub fn get_block_height(&self) -> TxSubmitOutcome<u64> {
        TxSubmitTask::new(self.transport, self.config).get_block_height()
    }

    /// Simulate the complete unsigned transaction envelope with a 1-signature
    /// zero placeholder prefix, request every required post account, verify the
    /// explicit context/err/account fields and return a bound receipt.
    pub fn simulate_position_transaction(
        &self,
        message: &UnsignedMessage,
        message_digest: MessageDigest,
        before_accounts: &[PositionAccountSnapshot],
    ) -> TxSubmitOutcome<SimulationReceipt> {
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let addresses: Vec<kamino_agent_data::shapes::AccountId> = before_accounts
            .iter()
            .map(|account| account.address().clone())
            .collect();
        let request_addresses = addresses.clone();
        let before = before_accounts.to_vec();
        let message_for_request = message.clone();
        let message_for_receipt = message.clone();
        rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "simulateTransaction",
                    rpc::simulate_params(&message_for_request, commitment, &request_addresses)?,
                ))
            },
            move |root| {
                let parsed = rpc::parse_simulation_detailed(root, &addresses)?;
                let mut diffs = Vec::with_capacity(parsed.post_accounts.len());
                for (snapshot, after) in before.iter().zip(parsed.post_accounts.iter()) {
                    diffs.push(
                        SimulatedAccountDiff::new(
                            snapshot.address().clone(),
                            after
                                .owner
                                .clone()
                                .ok_or(TxSubmitError::MalformedResponse)?,
                            snapshot.lamports(),
                            after.lamports,
                            snapshot.data().to_vec(),
                            after.data.clone(),
                        )
                        .map_err(|_| TxSubmitError::MalformedResponse)?,
                    );
                }
                SimulationReceipt::new(
                    message_for_receipt,
                    message_digest,
                    parsed.context_slot,
                    parsed.outcome,
                    diffs,
                )
                .map_err(|_| TxSubmitError::MalformedResponse)
            },
        )
    }

    /// Simulate with an explicit minimum context slot. The response must be
    /// at or above the floor. Post accounts may include explicit closures
    /// (`null` entries) so lifecycle evidence is preserved.
    pub fn simulate_position_transaction_at(
        &self,
        message: &UnsignedMessage,
        message_digest: MessageDigest,
        before_accounts: &[PositionAccountSnapshot],
        min_context_slot: Slot,
    ) -> PositionTaskResult<SimulationReceipt> {
        if min_context_slot.get() == 0 {
            return PositionTaskResult::Failed(position_failure(TxSubmitError::InvalidRequest));
        }
        let transport = self.transport;
        let config = self.config;
        let commitment = config.commitment();
        let addresses: Vec<kamino_agent_data::shapes::AccountId> = before_accounts
            .iter()
            .map(|account| account.address().clone())
            .collect();
        let request_addresses = addresses.clone();
        let before = before_accounts.to_vec();
        let message_for_request = message.clone();
        let message_for_receipt = message.clone();
        let outcome = rpc::call(
            transport,
            config,
            move || {
                Ok((
                    "simulateTransaction",
                    rpc::simulate_params_with_floor(
                        &message_for_request,
                        commitment,
                        &request_addresses,
                        Some(min_context_slot),
                    )?,
                ))
            },
            move |root| {
                let parsed = rpc::parse_simulation_detailed_with_closed(root, &addresses)?;
                if parsed.context_slot.get() < min_context_slot.get() {
                    return Err(TxSubmitError::MalformedResponse);
                }
                let mut diffs = Vec::with_capacity(parsed.post_accounts.len());
                for (snapshot, after) in before.iter().zip(parsed.post_accounts.iter()) {
                    let owner = if after.closed {
                        snapshot.owner().clone()
                    } else {
                        after
                            .owner
                            .clone()
                            .ok_or(TxSubmitError::MalformedResponse)?
                    };
                    diffs.push(
                        SimulatedAccountDiff::new(
                            snapshot.address().clone(),
                            owner,
                            snapshot.lamports(),
                            if after.closed { 0 } else { after.lamports },
                            snapshot.data().to_vec(),
                            if after.closed {
                                Vec::new()
                            } else {
                                after.data.clone()
                            },
                        )
                        .map_err(|_| TxSubmitError::MalformedResponse)?,
                    );
                }
                SimulationReceipt::new(
                    message_for_receipt,
                    message_digest,
                    parsed.context_slot,
                    parsed.outcome,
                    diffs,
                )
                .map_err(|_| TxSubmitError::MalformedResponse)
            },
        );
        position_outcome(outcome)
    }

    /// Simulate after deriving the newest floor across the snapshot batch slot,
    /// optional selection re-review slot and compiled blockhash context.
    pub fn simulate_position_transaction_with_context(
        &self,
        message: &UnsignedMessage,
        message_digest: MessageDigest,
        before_accounts: &[PositionAccountSnapshot],
        batch_slot: Slot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<SimulationReceipt> {
        let floor = match PositionRpcTask::latest_context_floor(
            batch_slot,
            selection_review_slot,
            blockhash_context_slot,
        ) {
            PositionTaskResult::Completed(floor) => floor,
            PositionTaskResult::Failed(failure) => {
                return PositionTaskResult::Failed(failure);
            }
        };
        self.simulate_position_transaction_at(message, message_digest, before_accounts, floor)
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
