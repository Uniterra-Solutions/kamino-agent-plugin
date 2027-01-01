//! v2 position execution port implementation.
//!
//! This module is self-contained so both the production `RealTaskRunner`
//! (behind the default-closed authorization posture) and the isolated test
//! assembly mount exactly the same execution code. Every effectful operation
//! validates its declared task descriptor, uses only the single frozen
//! transaction/signature handle, and returns fixed position error codes.

#![allow(dead_code)]

/// Host-local effect tag for the position execution port boundaries. Every
/// effectful entry checks the exact tag so wrong wiring is refused before any
/// effect; these tags stay local to the Host runtime, not shared declarations.
type PositionEffect = &'static str;

pub(super) const EFFECT_LOAD_PREVIEW: PositionEffect = "position_load_preview";
pub(super) const EFFECT_CLAIM_PREVIEW: PositionEffect = "position_claim_preview";
pub(super) const EFFECT_SIGNER_IDENTITY: PositionEffect = "position_signer_identity";
pub(super) const EFFECT_PREPARE_SIGN_REQUEST: PositionEffect = "position_prepare_sign_request";
pub(super) const EFFECT_SIGN_MESSAGE: PositionEffect = "position_sign_message";
pub(super) const EFFECT_ASSEMBLE_SIGNED: PositionEffect = "position_assemble_signed";
pub(super) const EFFECT_RECORD_SIGNATURE: PositionEffect = "position_record_signature";
pub(super) const EFFECT_BROADCAST: PositionEffect = "position_broadcast";
pub(super) const EFFECT_DELIVERY: PositionEffect = "position_delivery";
pub(super) const EFFECT_BLOCK_HEIGHT: PositionEffect = "position_block_height";
use uniclaviger_data::position::{PositionError, PositionStatus, PreviewRecord, PreviewState};
use uniclaviger_data::shapes::{Network, Revision, SafeError, SafeErrorCode, Slot, Timestamp};
use uniclaviger_data::signer::{
    SignMessageRequest, SignedMessage, SignerConnectionConfig, SignerProvider, SignerState,
};
use uniclaviger_data::write::{
    ConfirmationDigest, MAX_SIGNER_FRAME_BYTES, SignatureBytes, SignedTransaction, SignerPublicKey,
    SignerSocketPath, UnsignedMessage, WriteErrorCode,
};
use uniclaviger_signer_client::{
    PrepareRequestInput, PrepareRequestOutcome, PrepareRequestTask, SignerClient,
};
use uniclaviger_solana_tx::{TransactionError, VerifyFrozenInput, VerifyFrozenTask};
use uniclaviger_store::{
    ClaimPositionPreviewOutcome, ClaimPositionPreviewTask, ClosePositionPreviewOutcome,
    ClosePositionPreviewTask, LoadPositionPreviewOutcome, LoadPositionPreviewReason,
    LoadPositionPreviewTask, LocalStore, PreviewOutcome, PreviewSignatureStage,
    RecordPositionSignatureOutcome, RecordPositionSignatureTask,
};
use uniclaviger_tx_submit::{
    Commitment, PositionRpcTask, SendOutcome, SignatureStatus, SolanaRpcTransport, TxSubmitConfig,
    TxSubmitError,
};

pub(super) const MAX_SAME_BYTES_RESENDS: u8 = 2;
pub(super) const MAX_PRE_SIGN_REBUILDS: u8 = 2;
pub(super) const MAX_STATUS_ATTEMPTS: usize = 3;

fn raw(code: WriteErrorCode) -> PositionError {
    PositionError::Write { code }
}

fn contract() -> PositionError {
    raw(WriteErrorCode::ContractViolation)
}

/// The single Host runtime PositionDelivery table and its bounded scheduling
/// counters. Every delivery decision is answered here:
/// - broadcast Accepted/Duplicate enters local-signature tracking;
/// - an ambiguous/contradictory broadcast stays unknown and never resends;
/// - `processed` only queries again;
/// - `absent` resends the exact frozen bytes once only while the runtime
///   resend budget and a non-contradictory broadcast allow it;
/// - confirmed/finalized with no error is `Confirmed`, chain error `Failed`,
///   definite pre-send rejection `Rejected`, and exhausted/error/unknown
///   `Unknown` retaining the local signature.
/// It also owns the pre-sign blockhash-change rebuild budget (at most two
/// rebuilds, shrinkable) so no rebuild counter lives in the component task.
/// Time/attempt/delay/rebuild scheduling never enters any component task
/// machine state.
#[derive(Debug)]
pub(super) struct PositionDelivery {
    status_attempts: usize,
    resend_limit: u8,
    pre_sign_rebuild_limit: u8,
    status_queries: usize,
    resends: u8,
    pre_sign_rebuilds: u8,
    contradictory_signature: bool,
    final_status: Option<PositionStatus>,
}

impl Default for PositionDelivery {
    fn default() -> Self {
        Self {
            status_attempts: MAX_STATUS_ATTEMPTS,
            resend_limit: MAX_SAME_BYTES_RESENDS,
            pre_sign_rebuild_limit: MAX_PRE_SIGN_REBUILDS,
            status_queries: 0,
            resends: 0,
            pre_sign_rebuilds: 0,
            contradictory_signature: false,
            final_status: None,
        }
    }
}

/// Table answer for one observed local-signature status entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PositionDeliveryDecision {
    QueryAgain,
    ResendSameBytesOnce,
    Confirmed { slot: Slot },
    Failed,
    Unknown,
}

impl PositionDelivery {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn with_attempts(mut self, status_attempts: usize, resend_limit: u8) -> Self {
        self.status_attempts = status_attempts.max(1);
        self.resend_limit = resend_limit.min(MAX_SAME_BYTES_RESENDS);
        self
    }

    pub(super) fn with_pre_sign_rebuild_limit(mut self, rebuild_limit: u8) -> Self {
        self.pre_sign_rebuild_limit = rebuild_limit.min(MAX_PRE_SIGN_REBUILDS);
        self
    }

    /// Single runtime budget check for pre-sign blockhash-change rebuilds.
    pub(super) fn has_pre_sign_rebuild_budget(&self) -> bool {
        self.pre_sign_rebuilds < self.pre_sign_rebuild_limit
    }

    /// Consume one pre-sign rebuild sequence number from the runtime budget.
    pub(super) fn take_pre_sign_rebuild_sequence(&mut self) {
        self.pre_sign_rebuilds += 1;
    }

    fn has_status_budget(&self) -> bool {
        self.status_queries < self.status_attempts
    }

    fn take_status_attempt(&mut self) {
        self.status_queries += 1;
    }

    /// Single runtime budget check for an explicit same-bytes resend sequence.
    pub(super) fn has_resend_budget(&self) -> bool {
        self.resends < self.resend_limit
    }

    /// Issue the next explicit same-bytes resend sequence number.
    pub(super) fn take_resend_sequence(&mut self) {
        self.resends += 1;
    }

    fn note_contradictory_signature(&mut self) {
        self.contradictory_signature = true;
    }

    fn decide(&mut self, status: SignatureStatus) -> PositionDeliveryDecision {
        match status {
            SignatureStatus::Confirmed { slot, .. } | SignatureStatus::Finalized { slot, .. } => {
                PositionDeliveryDecision::Confirmed { slot }
            }
            SignatureStatus::Failed { .. } => PositionDeliveryDecision::Failed,
            SignatureStatus::Processed { .. } => PositionDeliveryDecision::QueryAgain,
            SignatureStatus::NotFound => {
                if self.contradictory_signature || !self.has_resend_budget() {
                    PositionDeliveryDecision::Unknown
                } else {
                    PositionDeliveryDecision::ResendSameBytesOnce
                }
            }
            SignatureStatus::Unknown { .. } => PositionDeliveryDecision::Unknown,
        }
    }
}

/// Per-runner execution state. It holds only the frozen public preview record,
/// one frozen signed transaction and the PositionDelivery runtime table; never
/// key material or a second handle.
#[derive(Debug)]
pub(super) struct PositionExecutionState {
    record: Option<PreviewRecord>,
    last_time: Option<Timestamp>,
    frozen: Option<SignedTransaction>,
    broadcast_started: bool,
    delivery: PositionDelivery,
}

impl Default for PositionExecutionState {
    fn default() -> Self {
        Self {
            record: None,
            last_time: None,
            frozen: None,
            broadcast_started: false,
            delivery: PositionDelivery::new(),
        }
    }
}

impl PositionExecutionState {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn with_attempts(mut self, status_attempts: usize, resend_limit: u8) -> Self {
        self.delivery = self.delivery.with_attempts(status_attempts, resend_limit);
        self
    }

    pub(super) fn with_pre_sign_rebuild_limit(mut self, rebuild_limit: u8) -> Self {
        self.delivery = self.delivery.with_pre_sign_rebuild_limit(rebuild_limit);
        self
    }

    /// Authorize one pre-sign blockhash-change rebuild through the runtime
    /// table; an exhausted budget refuses locally with `BoundsExceeded` and
    /// consumes no sequence.
    pub(super) fn pre_sign_rebuild_authorized(&mut self) -> Result<(), PositionError> {
        if !self.delivery.has_pre_sign_rebuild_budget() {
            return Err(raw(WriteErrorCode::BoundsExceeded));
        }
        self.delivery.take_pre_sign_rebuild_sequence();
        Ok(())
    }

    fn adopt_record(&mut self, record: PreviewRecord, now: Timestamp) {
        self.last_time = Some(now);
        self.record = Some(record);
    }

    fn current_record(&self) -> Option<&PreviewRecord> {
        self.record.as_ref()
    }

    /// Authorize and send one explicit same-bytes resend sequence through the
    /// single frozen-object send adapter. Different bytes, a pre-broadcast
    /// call, a terminal run or an exhausted runtime budget is refused locally
    /// with zero transport requests.
    pub(super) fn resend_authorized(
        &mut self,
        effect: PositionEffect,
        signed: &SignedTransaction,
        transport: &dyn SolanaRpcTransport,
        write_rpc_url: Option<&str>,
    ) -> Result<SendOutcome, PositionError> {
        if effect != EFFECT_BROADCAST {
            return Err(contract());
        }
        if !self.broadcast_started
            || self.frozen.as_ref() != Some(signed)
            || self.delivery.final_status.is_some()
        {
            return Err(contract());
        }
        if !self.delivery.has_resend_budget() {
            return Err(raw(WriteErrorCode::SubmitUnknown));
        }
        let config = map_tx_config(write_rpc_url)?;
        self.delivery.take_resend_sequence();
        PositionRpcTask::new(transport, &config)
            .send_frozen_transaction(signed)
            .into_result()
            .map_err(map_tx_error)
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
    effect: PositionEffect,
    digest: ConfirmationDigest,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if effect != EFFECT_LOAD_PREVIEW {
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
    effect: PositionEffect,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if effect != EFFECT_CLAIM_PREVIEW {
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
    effect: PositionEffect,
    socket: Option<&SignerSocketPath>,
) -> Result<SignerPublicKey, PositionError> {
    if effect != EFFECT_SIGNER_IDENTITY {
        return Err(contract());
    }
    let socket = require_socket(socket)?;
    let config = signer_config(socket)?;
    let identity = SignerClient::new(config).get_identity().map_err(raw)?;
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
    effect: PositionEffect,
    input: (UnsignedMessage, uniclaviger_data::shapes::RequestId, String),
) -> Result<SignMessageRequest, PositionError> {
    if effect != EFFECT_PREPARE_SIGN_REQUEST {
        return Err(contract());
    }
    let (message, request_id, context) = input;
    match PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
        request_id,
        message_bytes: message.bytes().to_vec(),
        context,
    }) {
        PrepareRequestOutcome::BoundRequest(bound) => Ok(bound.into_request()),
        PrepareRequestOutcome::Rejected(code) => Err(map_prepare_request_error(code)),
    }
}

fn map_prepare_request_error(code: WriteErrorCode) -> PositionError {
    match code {
        WriteErrorCode::UnsupportedNetwork => raw(WriteErrorCode::UnsupportedNetwork),
        WriteErrorCode::InvalidAmount
        | WriteErrorCode::AmountOutOfBounds
        | WriteErrorCode::UnsupportedOperation => raw(WriteErrorCode::InvalidAmount),
        _ => contract(),
    }
}

/// Sign the exact prepared request once and require the returned signer key to
/// equal the expected wallet signer.
pub(super) fn sign_message(
    effect: PositionEffect,
    socket: Option<&SignerSocketPath>,
    request: SignMessageRequest,
    expected_signer: &SignerPublicKey,
) -> Result<SignedMessage, PositionError> {
    if effect != EFFECT_SIGN_MESSAGE {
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
    effect: PositionEffect,
    message: &UnsignedMessage,
    signed: &SignedMessage,
    state: &mut PositionExecutionState,
) -> Result<SignedTransaction, PositionError> {
    if effect != EFFECT_ASSEMBLE_SIGNED {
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
    effect: PositionEffect,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    signature: uniclaviger_data::write::SignatureBytes,
    stage: PreviewSignatureStage,
    now: Timestamp,
    state: &mut PositionExecutionState,
) -> Result<PreviewRecord, PositionError> {
    if effect != EFFECT_RECORD_SIGNATURE {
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
    effect: PositionEffect,
    signed: &SignedTransaction,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<SendOutcome, PositionError> {
    if effect != EFFECT_BROADCAST {
        return Ok(SendOutcome::Rejected {
            code: WriteErrorCode::ContractViolation,
        });
    }
    if state.broadcast_started
        || state.frozen.as_ref() != Some(signed)
        || state.delivery.final_status.is_some()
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
    let outcome = PositionRpcTask::new(transport, &config).send_frozen_transaction(signed);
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
                state.delivery.note_contradictory_signature();
            }
            update_record_submitted(state, store, signed.signature());
            Err(map_tx_error(error))
        }
    }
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

/// Drive the Host PositionDelivery table over the frozen local signature:
/// bounded status queries, query-only `processed`, single same-bytes resends
/// on `absent` while the runtime budget allows, contradictory-signature
/// suppression, and terminal Confirmed/Failed/Unknown classification with
/// one preview-outcome record. The old signature-status inner loop and the
/// independent resend port are gone; only this table drives delivery.
pub(super) fn position_delivery(
    state: &mut PositionExecutionState,
    store: &LocalStore,
    effect: PositionEffect,
    signature: &SignatureBytes,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<PositionStatus, PositionError> {
    if effect != EFFECT_DELIVERY {
        return Err(contract());
    }
    if let Some(status) = state.delivery.final_status {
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
    let mut confirmed_slot = None;
    let outcome = loop {
        if !state.delivery.has_status_budget() {
            break PositionStatus::Unknown;
        }
        state.delivery.take_status_attempt();
        let statuses = match PositionRpcTask::new(transport, &config)
            .get_signature_statuses(&[*signature])
            .into_result()
        {
            Ok(statuses) => statuses,
            Err(_) => break PositionStatus::Unknown,
        };
        let Some(status) = statuses.statuses.into_iter().next() else {
            break PositionStatus::Unknown;
        };
        match state.delivery.decide(status) {
            PositionDeliveryDecision::QueryAgain => continue,
            PositionDeliveryDecision::ResendSameBytesOnce => {
                // A resend response is never treated as the first-broadcast
                // rejection; its outcome is intentionally ignored and the
                // same local signature is queried again.
                let _ =
                    state.resend_authorized(EFFECT_BROADCAST, &frozen, transport, write_rpc_url);
                continue;
            }
            PositionDeliveryDecision::Confirmed { slot } => {
                confirmed_slot = Some(slot);
                break PositionStatus::Confirmed;
            }
            PositionDeliveryDecision::Failed => break PositionStatus::Failed,
            PositionDeliveryDecision::Unknown => break PositionStatus::Unknown,
        }
    };
    state.delivery.final_status = Some(outcome);
    record_outcome_for_status(state, store, outcome, confirmed_slot);
    Ok(outcome)
}

/// Read the current block height through the single configured endpoint.
pub(super) fn block_height(
    effect: PositionEffect,
    transport: &dyn SolanaRpcTransport,
    write_rpc_url: Option<&str>,
) -> Result<u64, PositionError> {
    if effect != EFFECT_BLOCK_HEIGHT {
        return Err(contract());
    }
    let config = map_tx_config(write_rpc_url)?;
    PositionRpcTask::new(transport, &config)
        .get_block_height()
        .into_result()
        .map_err(map_tx_error)
}
