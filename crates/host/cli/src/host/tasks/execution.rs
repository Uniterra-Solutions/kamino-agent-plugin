//! v2 position execution port implementation.
//!
//! This module is self-contained so both the production `RealTaskRunner`
//! (behind the default-closed authorization posture) and the isolated test
//! assembly mount exactly the same execution code. Every effectful operation
//! validates its declared task descriptor, uses only the single frozen
//! transaction/signature handle, and returns fixed position error codes.

#![allow(dead_code)]

use uniclaviger_component_task_contract::contracts::{
    CheckPositionSignatureStatusTask, PreviewStoreTask as PreviewStoreContract,
    ReadPositionBlockHeightTask, SignMessageTask, SubmitTransactionTask, TaskContract,
    TaskDescriptor,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{PositionError, PositionStatus, PreviewRecord, PreviewState};
use uniclaviger_data::shapes::{Network, Revision, SafeError, SafeErrorCode, Slot, Timestamp};
use uniclaviger_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignMessageRequest, SignatureScheme, SignedMessage,
    SignerConnectionConfig, SignerProvider, SignerState,
};
use uniclaviger_data::write::{
    ConfirmationDigest, MAX_SIGNER_FRAME_BYTES, SignedTransaction, SignerPublicKey,
    SignerSocketPath, UnsignedMessage, WriteErrorCode,
};
use uniclaviger_signer_client::{
    PrepareSignRequestTask as SignerPrepareSignRequestTask, SignerClient,
};
use uniclaviger_solana_tx::{TransactionError, VerifyFrozenInput, VerifyFrozenTask};
use uniclaviger_store::{
    ClaimPositionPreviewOutcome, ClaimPositionPreviewTask, ClosePositionPreviewOutcome,
    ClosePositionPreviewTask, LoadPositionPreviewOutcome, LoadPositionPreviewReason,
    LoadPositionPreviewTask, LocalStore, PreviewOutcome, PreviewSignatureStage,
    RecordPositionSignatureOutcome, RecordPositionSignatureTask,
};
use uniclaviger_tx_submit::{
    Commitment, SendOutcome, SignatureStatus, SolanaRpcTransport, TxSubmitConfig, TxSubmitError,
    TxSubmitTask,
};

pub(super) const MAX_SAME_BYTES_RESENDS: u8 = 2;
pub(super) const MAX_STATUS_ATTEMPTS: usize = 3;

fn raw(code: WriteErrorCode) -> PositionError {
    PositionError::Write { code }
}

fn contract() -> PositionError {
    raw(WriteErrorCode::ContractViolation)
}

/// Per-runner execution state. It holds only the frozen public preview record
/// and one frozen signed transaction; never key material or a second handle.
#[derive(Debug)]
pub(super) struct PositionExecutionState {
    record: Option<PreviewRecord>,
    last_time: Option<Timestamp>,
    frozen: Option<SignedTransaction>,
    broadcast_started: bool,
    contradictory_send_response: bool,
    resends: u8,
    status_attempts: usize,
    resend_limit: u8,
    final_status: Option<PositionStatus>,
}

impl Default for PositionExecutionState {
    fn default() -> Self {
        Self {
            record: None,
            last_time: None,
            frozen: None,
            broadcast_started: false,
            contradictory_send_response: false,
            resends: 0,
            status_attempts: MAX_STATUS_ATTEMPTS,
            resend_limit: MAX_SAME_BYTES_RESENDS,
            final_status: None,
        }
    }
}

impl PositionExecutionState {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn with_attempts(mut self, status_attempts: usize, resend_limit: u8) -> Self {
        self.status_attempts = status_attempts.max(1);
        self.resend_limit = resend_limit.min(MAX_SAME_BYTES_RESENDS);
        self
    }

    fn adopt_record(&mut self, record: PreviewRecord, now: Timestamp) {
        self.last_time = Some(now);
        self.record = Some(record);
    }

    fn current_record(&self) -> Option<&PreviewRecord> {
        self.record.as_ref()
    }
    /// Single runtime budget check for an explicit same-bytes resend sequence.
    fn has_resend_budget(&self) -> bool {
        self.resends < self.resend_limit
    }

    /// Issue the next explicit same-bytes resend sequence number.
    fn take_resend_sequence(&mut self) {
        self.resends += 1;
    }
}

fn map_safe_error(error: SafeError, default: PositionError) -> PositionError {
    match error.code {
        SafeErrorCode::ContractViolation => contract(),
        SafeErrorCode::InvalidInput => raw(WriteErrorCode::InvalidAmount),
        SafeErrorCode::UnsupportedSource => raw(WriteErrorCode::UnsupportedNetwork),
        _ => default,
    }
}

fn map_load_record_error(reason: LoadPositionPreviewReason) -> PositionError {
    match reason {
        LoadPositionPreviewReason::Expired | LoadPositionPreviewReason::BackwardsClock => {
            raw(WriteErrorCode::ConfirmationExpired)
        }
        LoadPositionPreviewReason::Corrupt
        | LoadPositionPreviewReason::Insecure
        | LoadPositionPreviewReason::Unreadable => PositionError::PreviewUnavailable,
    }
}

fn map_store_mutation_error(error: SafeError) -> PositionError {
    match error.code {
        SafeErrorCode::ContractViolation => contract(),
        _ => PositionError::PreviewUnavailable,
    }
}

fn map_tx_error(error: TxSubmitError) -> PositionError {
    match error {
        TxSubmitError::UnsupportedNetwork => raw(WriteErrorCode::UnsupportedNetwork),
        TxSubmitError::FeeUnavailable => PositionError::FeeUnavailable,
        TxSubmitError::FeeExceeded => PositionError::FeeExceeded,
        TxSubmitError::RentExceeded => raw(WriteErrorCode::BoundsExceeded),
        TxSubmitError::BlockhashExpired => raw(WriteErrorCode::BlockhashExpired),
        TxSubmitError::ResendMismatch => contract(),
        TxSubmitError::SignatureMismatch
        | TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::RateLimited
        | TxSubmitError::ServerError
        | TxSubmitError::HttpRejected { .. }
        | TxSubmitError::JsonRpcError { .. }
        | TxSubmitError::MalformedResponse
        | TxSubmitError::RetryLimitExceeded => raw(WriteErrorCode::SubmitUnknown),
        TxSubmitError::InvalidRequest => contract(),
    }
}

fn map_tx_config(url: Option<&str>) -> Result<TxSubmitConfig, PositionError> {
    let url = url.ok_or(PositionError::InvalidRpcUrl)?;
    TxSubmitConfig::new(Network::MainnetBeta, url, Commitment::Confirmed)
        .map_err(|_| PositionError::InvalidRpcUrl)
}

fn signer_config(socket: &SignerSocketPath) -> Result<SignerConnectionConfig, PositionError> {
    let max_frame = u32::try_from(MAX_SIGNER_FRAME_BYTES).unwrap_or(u32::MAX);
    SignerConnectionConfig::new(socket.clone(), max_frame).map_err(|_| contract())
}

fn require_socket(socket: Option<&SignerSocketPath>) -> Result<&SignerSocketPath, PositionError> {
    socket.ok_or_else(|| raw(WriteErrorCode::SignerUnavailable))
}

fn update_record_submitted(
    state: &mut PositionExecutionState,
    store: &LocalStore,
    signature: uniclaviger_data::write::SignatureBytes,
) {
    let Some(record) = state.record.clone() else {
        return;
    };
    if !matches!(record.state(), PreviewState::Frozen { .. }) {
        return;
    }
    let now = state.last_time.unwrap_or_else(|| record.issued_at());
    let result = RecordPositionSignatureTask::new(store).record(
        record.digest(),
        record.revision(),
        signature,
        PreviewSignatureStage::Submitted,
        now,
    );
    if let RecordPositionSignatureOutcome::Recorded(updated) = result {
        state.record = Some(updated);
    }
}

fn record_outcome(state: &mut PositionExecutionState, store: &LocalStore, outcome: PreviewOutcome) {
    let Some(record) = state.record.clone() else {
        return;
    };
    if matches!(record.state(), PreviewState::Frozen { .. }) {
        let Some(signature) = signature_of_record(&record) else {
            return;
        };
        update_record_submitted(state, store, signature);
    }
    let Some(record) = state.record.clone() else {
        return;
    };
    let now = state.last_time.unwrap_or_else(|| record.issued_at());
    let result = ClosePositionPreviewTask::new(store).close(
        record.digest(),
        record.revision(),
        outcome,
        now,
    );
    if let ClosePositionPreviewOutcome::Closed(updated) = result {
        state.record = Some(updated);
    }
}

fn signature_of_record(record: &PreviewRecord) -> Option<uniclaviger_data::write::SignatureBytes> {
    match record.state() {
        PreviewState::SignedVerified { signature, .. }
        | PreviewState::Frozen { signature, .. }
        | PreviewState::Submitted { signature, .. }
        | PreviewState::Confirmed { signature, .. } => Some(*signature),
        PreviewState::Failed { signature, .. } | PreviewState::Unknown { signature, .. } => {
            *signature
        }
        PreviewState::Available | PreviewState::Claimed { .. } => None,
    }
}

/// Load the original preview record through the Host-exclusive preview store.
pub(super) fn load_preview(
    store: &LocalStore,
    task: TaskDescriptor,
    digest: ConfirmationDigest,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if task != PreviewStoreContract::descriptor() {
        return Err(contract());
    }
    match LoadPositionPreviewTask::new(store).load(digest, now) {
        LoadPositionPreviewOutcome::Loaded(record) => {
            state.adopt_record(record.clone(), now);
            Ok(record)
        }
        LoadPositionPreviewOutcome::Missing(_) | LoadPositionPreviewOutcome::BadVersion(_) => {
            Err(PositionError::PreviewUnavailable)
        }
        LoadPositionPreviewOutcome::IllegalTransition { reason, .. } => {
            Err(map_load_record_error(reason))
        }
    }
}

/// CAS-claim the original preview record. A lost race or expired window is
/// refused without any signer, broadcast or status effect.
pub(super) fn claim_preview(
    store: &LocalStore,
    task: TaskDescriptor,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if task != PreviewStoreContract::descriptor() {
        return Err(contract());
    }
    match ClaimPositionPreviewTask::new(store).claim(digest, expected_revision, now) {
        ClaimPositionPreviewOutcome::Claimed(record) => {
            state.adopt_record(record.clone(), now);
            Ok(record)
        }
        ClaimPositionPreviewOutcome::ExpiredAtClaim(_) => {
            Err(raw(WriteErrorCode::ConfirmationExpired))
        }
        ClaimPositionPreviewOutcome::RevisionConflict(_)
        | ClaimPositionPreviewOutcome::IllegalTransition(_) => Err(PositionError::PreviewConsumed),
    }
}

/// Read the public signer identity and require the v1 sign protocol, Ed25519
/// scheme, OpenSSL provider, mainnet-beta support and unlocked/ready state.
pub(super) fn signer_identity(
    task: TaskDescriptor,
    socket: Option<&SignerSocketPath>,
) -> Result<SignerPublicKey, PositionError> {
    if task != SignMessageTask::descriptor() {
        return Err(contract());
    }
    let socket = require_socket(socket)?;
    let config = signer_config(socket)?;
    let identity = SignerClient::new(config).get_identity().map_err(raw)?;
    if identity.protocol_version() != SIGNER_PROTOCOL_VERSION
        || identity.scheme() != SignatureScheme::Ed25519
        || !identity.network_supported().contains(&Network::MainnetBeta)
    {
        return Err(contract());
    }
    match identity.provider() {
        SignerProvider::OpenSsl => {}
        SignerProvider::Hardware => {
            return Err(raw(WriteErrorCode::HardwareSignerUnavailable));
        }
    }
    if identity.state() != SignerState::Unlocked {
        return Err(raw(WriteErrorCode::SignerLocked));
    }
    Ok(identity.signer_public_key().clone())
}

/// Prepare one exact signer request through the J task encapsulation without
/// touching the signer socket.
pub(super) fn prepare_signer_request(
    task: TaskDescriptor,
    input: (UnsignedMessage, uniclaviger_data::shapes::RequestId, String),
) -> Result<SignMessageRequest, PositionError> {
    let prepared = SignerPrepareSignRequestTask::new().prepare_sign_request(task, input);
    match prepared {
        ProcessResult::Completed(request) => Ok(request),
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => Err(map_safe_error(error, contract())),
    }
}

/// Sign the exact prepared request once and require the returned signer key to
/// equal the expected wallet signer.
pub(super) fn sign_message(
    task: TaskDescriptor,
    socket: Option<&SignerSocketPath>,
    request: SignMessageRequest,
    expected_signer: &SignerPublicKey,
) -> Result<SignedMessage, PositionError> {
    if task != SignMessageTask::descriptor() {
        return Err(contract());
    }
    let socket = require_socket(socket)?;
    let config = signer_config(socket)?;
    SignerClient::new(config)
        .sign_message_expecting(expected_signer, &request)
        .map_err(raw)
}

fn map_transaction_error(error: TransactionError) -> PositionError {
    match error {
        TransactionError::TransactionTooLarge
        | TransactionError::TooManyAccounts
        | TransactionError::InstructionDataTooLarge => raw(WriteErrorCode::TransactionTooLarge),
        TransactionError::SignatureInvalid
        | TransactionError::SignerMismatch
        | TransactionError::FeePayerMismatch
        | TransactionError::MessageDigestMismatch => PositionError::InvalidSignature,
        _ => contract(),
    }
}

/// Locally verify the signature over the exact v0 message bytes and build the
/// single frozen signed transaction handle.
pub(super) fn assemble_signed(
    task: TaskDescriptor,
    message: &UnsignedMessage,
    signed: &SignedMessage,
    state: &mut PositionExecutionState,
) -> Result<SignedTransaction, PositionError> {
    if task != SignMessageTask::descriptor() {
        return Err(contract());
    }
    let assembled = VerifyFrozenTask::new().verify(&VerifyFrozenInput::Position(
        message.clone(),
        signed.signature(),
    ));
    match assembled.into_result() {
        Ok(transaction) => {
            if state.frozen.is_some() {
                return Err(contract());
            }
            state.frozen = Some(transaction.clone());
            Ok(transaction)
        }
        Err(error) => Err(map_transaction_error(error)),
    }
}

/// Persist one verified signature progress state in the preview record.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_signature(
    store: &LocalStore,
    task: TaskDescriptor,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    signature: uniclaviger_data::write::SignatureBytes,
    stage: PreviewSignatureStage,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if task != PreviewStoreContract::descriptor() {
        return Err(contract());
    }
    if stage == PreviewSignatureStage::SignedVerified
        && state
            .frozen
            .as_ref()
            .is_some_and(|signed| signed.signature() != signature)
    {
        return Err(PositionError::InvalidSignature);
    }
    match RecordPositionSignatureTask::new(store).record(
        digest,
        expected_revision,
        signature,
        stage,
        now,
    ) {
        RecordPositionSignatureOutcome::Recorded(record) => {
            state.adopt_record(record.clone(), now);
            Ok(record)
        }
        RecordPositionSignatureOutcome::RevisionConflict(error)
        | RecordPositionSignatureOutcome::IllegalTransition(error) => {
            Err(map_store_mutation_error(error))
        }
    }
}

/// Broadcast the frozen signed transaction once. A definite rejection is a
/// `Rejected` outcome; an ambiguous/transport failure returns an error so the
/// decision task records the broadcast as ambiguous and tracks the local
/// signature. No transport retry is ever implied.
pub(super) fn broadcast(
    state: &mut PositionExecutionState,
    store: &LocalStore,
    task: TaskDescriptor,
    signed: &SignedTransaction,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<SendOutcome, PositionError> {
    if task != SubmitTransactionTask::descriptor() {
        return Ok(SendOutcome::Rejected {
            code: WriteErrorCode::ContractViolation,
        });
    }
    if state.broadcast_started
        || state.frozen.as_ref() != Some(signed)
        || state.final_status.is_some()
    {
        return Ok(SendOutcome::Rejected {
            code: WriteErrorCode::ContractViolation,
        });
    }
    let frozen_record_ok = state.current_record().is_some_and(|record| {
        matches!(
            record.state(),
            PreviewState::Frozen { signature, .. } if *signature == signed.signature()
        )
    });
    if !frozen_record_ok {
        return Ok(SendOutcome::Rejected {
            code: WriteErrorCode::ContractViolation,
        });
    }
    let config = match map_tx_config(write_rpc_url) {
        Ok(config) => config,
        Err(_) => {
            return Ok(SendOutcome::Rejected {
                code: WriteErrorCode::ContractViolation,
            });
        }
    };
    state.broadcast_started = true;
    let outcome = TxSubmitTask::new(transport, &config).send_transaction(signed);
    match outcome.into_result() {
        Ok(SendOutcome::Rejected { code }) => {
            record_outcome(state, store, PreviewOutcome::Failed);
            Ok(SendOutcome::Rejected { code })
        }
        Ok(outcome @ SendOutcome::Accepted { .. })
        | Ok(outcome @ SendOutcome::DuplicateAccepted { .. }) => {
            update_record_submitted(state, store, signed.signature());
            Ok(outcome)
        }
        Err(error) => {
            if error == TxSubmitError::SignatureMismatch {
                state.contradictory_send_response = true;
            }
            update_record_submitted(state, store, signed.signature());
            Err(map_tx_error(error))
        }
    }
}

/// Resend the exact same frozen bytes as one explicit sequence step. Never
/// builds, re-signs or substitutes a different transaction.
pub(super) fn resend(
    state: &mut PositionExecutionState,
    task: TaskDescriptor,
    signed: &SignedTransaction,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<SendOutcome, PositionError> {
    if task != SubmitTransactionTask::descriptor() {
        return Err(contract());
    }
    if !state.broadcast_started
        || state.frozen.as_ref() != Some(signed)
        || state.final_status.is_some()
    {
        return Err(contract());
    }
    if !state.has_resend_budget() {
        return Err(raw(WriteErrorCode::SubmitUnknown));
    }
    let config = map_tx_config(write_rpc_url)?;
    state.take_resend_sequence();
    TxSubmitTask::new(transport, &config)
        .send_transaction(signed)
        .into_result()
        .map_err(map_tx_error)
}

fn record_outcome_for_status(
    state: &mut PositionExecutionState,
    store: &LocalStore,
    status: PositionStatus,
    slot: Option<Slot>,
) {
    match status {
        PositionStatus::Confirmed => {
            record_outcome(
                state,
                store,
                PreviewOutcome::Confirmed {
                    slot: slot.unwrap_or(Slot(0)),
                },
            );
        }
        PositionStatus::Failed => record_outcome(state, store, PreviewOutcome::Failed),
        PositionStatus::Unknown => record_outcome(state, store, PreviewOutcome::Unknown),
        _ => {}
    }
}

/// Track the frozen local signature through bounded status queries and at most
/// two explicit same-bytes resends. `processed` is queried without resend;
/// confirmed/finalized with `err=null` is the only success; chain errors are
/// `failed`; missing/exhausted/contradictory results are `unknown`.
pub(super) fn signature_status(
    state: &mut PositionExecutionState,
    store: &LocalStore,
    task: TaskDescriptor,
    signature: &uniclaviger_data::write::SignatureBytes,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<PositionStatus, PositionError> {
    if task != CheckPositionSignatureStatusTask::descriptor() {
        return Err(contract());
    }
    if let Some(status) = state.final_status {
        return Ok(status);
    }
    if !state.broadcast_started {
        return Err(contract());
    }
    let Some(frozen) = state.frozen.clone() else {
        return Err(contract());
    };
    if frozen.signature() != *signature {
        return Err(contract());
    }
    let config = map_tx_config(write_rpc_url)?;
    let mut attempts = 0usize;
    let mut confirmed_slot = None;
    let outcome = loop {
        if attempts >= state.status_attempts {
            break PositionStatus::Unknown;
        }
        attempts += 1;
        let statuses = match TxSubmitTask::new(transport, &config)
            .get_signature_statuses(&[*signature])
            .into_result()
        {
            Ok(statuses) => statuses,
            Err(_) => break PositionStatus::Unknown,
        };
        let Some(status) = statuses.statuses.into_iter().next() else {
            break PositionStatus::Unknown;
        };
        match status {
            SignatureStatus::Confirmed { slot, .. } | SignatureStatus::Finalized { slot, .. } => {
                confirmed_slot = Some(slot);
                break PositionStatus::Confirmed;
            }
            SignatureStatus::Failed { .. } => break PositionStatus::Failed,
            SignatureStatus::Processed { .. } => {
                // Only query; never resend and never confirm a processed entry.
                continue;
            }
            SignatureStatus::NotFound => {
                if state.contradictory_send_response || !state.has_resend_budget() {
                    break PositionStatus::Unknown;
                }
                state.take_resend_sequence();
                // Explicit same-bytes resend sequence (1 or 2) on the frozen
                // handle; the next loop iteration queries the same signature.
                let _ = TxSubmitTask::new(transport, &config)
                    .send_transaction(&frozen)
                    .into_result();
                continue;
            }
            SignatureStatus::Unknown { .. } => break PositionStatus::Unknown,
        }
    };
    state.final_status = Some(outcome);
    record_outcome_for_status(state, store, outcome, confirmed_slot);
    Ok(outcome)
}

/// Read the current block height through the single configured endpoint.
pub(super) fn block_height(
    task: TaskDescriptor,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<u64, PositionError> {
    if task != ReadPositionBlockHeightTask::descriptor() {
        return Err(contract());
    }
    let config = map_tx_config(write_rpc_url)?;
    TxSubmitTask::new(transport, &config)
        .get_block_height()
        .into_result()
        .map_err(map_tx_error)
}
