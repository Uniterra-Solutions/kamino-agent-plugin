//! Bridge attestation status machine, candidate selection and resume planning.
//!
//! Status and resume consume only durable transfer facts and typed attestation
//! answers. They never request a signature, never broadcast, never produce a
//! new burn and never wait or retry inside the state machine. Multiple message
//! candidates require an explicit caller selection; no candidate is guessed.

use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::Timestamp;

use crate::policy::{bridge_error, contract_violation};

uniclaviger_kernel::machine! {
    /// Attestation status flow: awaiting -> pending/expired/ready/rate-limited
    /// or explicit manual intervention. Reattestation only returns to awaiting
    /// the attestation answer and never authorizes a chain operation.
    pub bridge_attestation_flow {
        initial: Awaiting;
        states { Awaiting, Pending, Expired, Ready, RateLimited }
        terminal { ManualIntervention }
        events {
            PendingAnswer,
            ExpiredAnswer,
            ReadyAnswer,
            RateLimitedAnswer,
            UnavailableAnswer,
            ReattestRequested
        }
        open {}
        transitions {
            Awaiting {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Pending {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Expired {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
            Ready {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Ready,
            }
            RateLimited {
                PendingAnswer => Pending,
                ExpiredAnswer => Expired,
                ReadyAnswer => Ready,
                RateLimitedAnswer => RateLimited,
                UnavailableAnswer => ManualIntervention,
                ReattestRequested => Awaiting,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ResolveEvidence operation: associate protocol-observed and source
    /// evidence with the durable transfer record's product facts, resolve the
    /// record's expected transfer facts/effective message identity and derive
    /// the status evidence answers. Every other cell is an explicit reject
    /// returning `None` with no self-loop.
    pub resolve_evidence_flow {
        initial: Requested;
        states { Requested, Resolving, Finalizing }
        terminal {
            Matched, PendingVerification, Conflicting,
            IdentityMismatch, InvalidAttestation
        }
        events {
            Begin, ResolvedMatched, ResolvedPendingVerification,
            ResolvedConflicting, ResolvedIdentityMismatch,
            ResolvedInvalidAttestation, Finalize, ReachMatched,
            ReachPendingVerification, ReachConflicting,
            ReachIdentityMismatch, ReachInvalidAttestation
        }
        open {}
        transitions {
            Requested { Begin => Resolving }
            Resolving {
                ResolvedMatched => Finalizing,
                ResolvedPendingVerification => Finalizing,
                ResolvedConflicting => Finalizing,
                ResolvedIdentityMismatch => Finalizing,
                ResolvedInvalidAttestation => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachMatched => Matched,
                ReachPendingVerification => PendingVerification,
                ReachConflicting => Conflicting,
                ReachIdentityMismatch => IdentityMismatch,
                ReachInvalidAttestation => InvalidAttestation,
            }
        }
        reject {
            Requested {
                ResolvedMatched, ResolvedPendingVerification,
                ResolvedConflicting, ResolvedIdentityMismatch,
                ResolvedInvalidAttestation, Finalize, ReachMatched,
                ReachPendingVerification, ReachConflicting,
                ReachIdentityMismatch, ReachInvalidAttestation
            }
            Resolving {
                Begin, Finalize, ReachMatched, ReachPendingVerification,
                ReachConflicting, ReachIdentityMismatch,
                ReachInvalidAttestation
            }
            Finalizing {
                Begin, ResolvedMatched, ResolvedPendingVerification,
                ResolvedConflicting, ResolvedIdentityMismatch,
                ResolvedInvalidAttestation
            }
        }
    }
}

/// Protocol-observed message facts supplied by the Host after the cctp
/// BindMessage protocol operation. The component owns only the product
/// association with the durable transfer record and the recipient-word
/// relation, never protocol parsing or template comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedMessageEvidence<'a> {
    pub message_id: MessageId,
    pub source_domain: CctpDomain,
    pub destination_domain: CctpDomain,
    pub asset: NativeUsdcAsset,
    pub amount: UsdcAmount,
    pub payer: ChainAccountAddress,
    pub mint_recipient: [u8; 32],
    pub solana_recipient: Option<&'a SolanaUsdcRecipient>,
}

/// Optional declaration of the product facts, payer and message identity that
/// one observed message must match. Absent fields are not guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceExpectation<'a> {
    pub verified: Option<&'a VerifiedTransferFacts>,
    pub payer: Option<&'a ChainAccountAddress>,
    pub message_id: Option<MessageId>,
}

/// Product association resolved from one durable transfer record: the checked
/// expected transfer facts, payer, source observation identity and the
/// original/attested/effective message identities. The top-level recorded
/// message identity is never rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRecordEvidence {
    pub verified: VerifiedTransferFacts,
    pub payer: ChainAccountAddress,
    pub source_step: Option<BridgeWriteStep>,
    pub source_tx: Option<BridgeTransactionIdentity>,
    pub recorded_message_id: Option<MessageId>,
    pub attested_message_id: Option<MessageId>,
    pub effective_message_id: Option<MessageId>,
}

/// Product association resolved from one observed protocol message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMessageEvidence {
    pub verified: VerifiedTransferFacts,
    pub payer: ChainAccountAddress,
    pub message_id: MessageId,
}

/// Product association state of one source/destination chain observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceEvidenceState {
    Pending,
    Confirmed,
    Failed,
    Unknown,
}

/// Current-round source transaction observation supplied by the Host. The
/// component owns whether and how this observation reconciles the durable
/// record; the Host only performs the typed read and CAS application.
#[derive(Debug, Clone)]
pub struct ObservedSourceEvidence<'a> {
    pub step: BridgeWriteStep,
    pub transaction: &'a BridgeTransactionIdentity,
    pub state: SourceEvidenceState,
    pub block_number: Option<u64>,
    pub message_id: Option<MessageId>,
    pub verified: Option<&'a VerifiedTransferFacts>,
    pub receipt_error: Option<&'a BridgeError>,
}

/// Current-round proof confirmation answer supplied by the Host. The Host
/// maps its adapter result to this neutral state; proof status/next-step/error
/// judgement belongs to ResolveEvidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProofEvidenceState {
    Ready,
    Pending,
    Expired,
    FastExpired,
    RateLimited,
    Unavailable,
    Refused,
}

#[derive(Debug, Clone)]
pub struct ObservedProofEvidence<'a> {
    pub state: ProofEvidenceState,
    pub attestation: Option<&'a IrisAttestation>,
    pub rebound_message_id: Option<MessageId>,
    pub observed_at: Timestamp,
}

/// Current-round destination transaction observation for a submitted but not
/// yet settled receive step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedDestinationEvidence {
    pub state: SourceEvidenceState,
}

/// Ordered record transition proposed by ResolveEvidence. The Host applies
/// each transition through the store CAS separately from this-round
/// observation judgement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordTransition {
    pub record: BridgeTransferRecord,
    pub observed_at: Timestamp,
}

/// One Host-issued proof query required by the current source/record facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofQueryRequest {
    pub transaction: BridgeTransactionIdentity,
    pub message_id: MessageId,
    pub observed_block: Option<u64>,
}

/// Resolved status evidence answer. It answers the association class and
/// carries the report facts, ordered record transitions and any required
/// Host read (proof query or destination observation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResolution {
    pub complete: bool,
    pub proof_request: Option<ProofQueryRequest>,
    pub destination_query: Option<BridgeTransactionIdentity>,
    pub record_transitions: Vec<RecordTransition>,
    pub report_status: BridgeTransferStatus,
    pub next_step: BridgeNextStep,
    pub step_result: BridgeStepResult,
    pub submitted: SubmittedState,
    pub error: Option<BridgeError>,
    pub warnings: Vec<String>,
    pub source_tx: Option<BridgeTransactionIdentity>,
    pub destination_tx: Option<BridgeTransactionIdentity>,
    pub attestation: Option<IrisAttestation>,
    pub message_id: Option<MessageId>,
    pub conflicting: bool,
}

/// Matched evidence payload distinguishes record, observed-message and
/// status-evidence answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedEvidence {
    Record(ResolvedRecordEvidence),
    Message(ResolvedMessageEvidence),
    Status(StatusResolution),
}

/// Declared input for the ResolveEvidence operation.
#[derive(Debug, Clone)]
pub enum ResolveEvidenceInput<'a> {
    Record {
        record: &'a BridgeTransferRecord,
        asset: NativeUsdcAsset,
    },
    Observe {
        observed: &'a ObservedMessageEvidence<'a>,
        expectation: Option<&'a EvidenceExpectation<'a>>,
    },
    Status {
        record: &'a BridgeTransferRecord,
        source: Option<&'a ObservedSourceEvidence<'a>>,
        proof: Option<&'a ObservedProofEvidence<'a>>,
        destination: Option<ObservedDestinationEvidence>,
        now: Timestamp,
    },
}

/// ResolveEvidence answer classes: matched evidence, pending verification,
/// conflicting evidence, identity mismatch and invalid attestation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveEvidenceOutcome {
    Matched(ResolvedEvidence),
    PendingVerification(ResolvedEvidence),
    Conflicting(ResolvedEvidence),
    IdentityMismatch,
    InvalidAttestation,
}

impl ResolveEvidenceOutcome {
    pub fn terminal_state(&self) -> resolve_evidence_flow::State {
        match self {
            Self::Matched(_) => resolve_evidence_flow::State::Matched,
            Self::PendingVerification(_) => resolve_evidence_flow::State::PendingVerification,
            Self::Conflicting(_) => resolve_evidence_flow::State::Conflicting,
            Self::IdentityMismatch => resolve_evidence_flow::State::IdentityMismatch,
            Self::InvalidAttestation => resolve_evidence_flow::State::InvalidAttestation,
        }
    }
}

/// The single public ResolveEvidence operation handle. It also exposes the
/// single effective-message-identity lookup used by the component and Host.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResolveEvidenceTask;

impl ResolveEvidenceTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ResolveEvidenceInput<'_>) -> ResolveEvidenceOutcome {
        let mut state = resolve_evidence_flow::State::Requested
            .step(resolve_evidence_flow::Event::Begin)
            .expect("resolve_evidence_flow accepts Begin from Requested");
        let judged = match input {
            ResolveEvidenceInput::Record { record, asset } => {
                judge_record_evidence(record, asset).map(ResolvedEvidence::Record)
            }
            ResolveEvidenceInput::Observe {
                observed,
                expectation,
            } => judge_observed_evidence(observed, expectation).map(ResolvedEvidence::Message),
            ResolveEvidenceInput::Status {
                record,
                source,
                proof,
                destination,
                now,
            } => Ok(ResolvedEvidence::Status(
                judge_status(record, source, proof, destination, now).0,
            )),
        };
        let outcome = match judged {
            Ok(ResolvedEvidence::Status(resolution)) => {
                let class = status_class(&resolution);
                let evidence = ResolvedEvidence::Status(resolution);
                match class {
                    StatusEvidenceClass::Matched => ResolveEvidenceOutcome::Matched(evidence),
                    StatusEvidenceClass::PendingVerification => {
                        ResolveEvidenceOutcome::PendingVerification(evidence)
                    }
                    StatusEvidenceClass::Conflicting => {
                        ResolveEvidenceOutcome::Conflicting(evidence)
                    }
                }
            }
            Ok(ResolvedEvidence::Record(resolved)) => {
                ResolveEvidenceOutcome::Matched(ResolvedEvidence::Record(resolved))
            }
            Ok(ResolvedEvidence::Message(resolved)) => {
                ResolveEvidenceOutcome::Matched(ResolvedEvidence::Message(resolved))
            }
            Err(JudgedEvidenceError::IdentityMismatch) => {
                ResolveEvidenceOutcome::IdentityMismatch
            }
            Err(JudgedEvidenceError::InvalidAttestation) => {
                ResolveEvidenceOutcome::InvalidAttestation
            }
        };
        let match_event = match &outcome {
            ResolveEvidenceOutcome::Matched(_) => resolve_evidence_flow::Event::ResolvedMatched,
            ResolveEvidenceOutcome::PendingVerification(_) => {
                resolve_evidence_flow::Event::ResolvedPendingVerification
            }
            ResolveEvidenceOutcome::Conflicting(_) => {
                resolve_evidence_flow::Event::ResolvedConflicting
            }
            ResolveEvidenceOutcome::IdentityMismatch => {
                resolve_evidence_flow::Event::ResolvedIdentityMismatch
            }
            ResolveEvidenceOutcome::InvalidAttestation => {
                resolve_evidence_flow::Event::ResolvedInvalidAttestation
            }
        };
        let reach_event = match &outcome {
            ResolveEvidenceOutcome::Matched(_) => resolve_evidence_flow::Event::ReachMatched,
            ResolveEvidenceOutcome::PendingVerification(_) => {
                resolve_evidence_flow::Event::ReachPendingVerification
            }
            ResolveEvidenceOutcome::Conflicting(_) => {
                resolve_evidence_flow::Event::ReachConflicting
            }
            ResolveEvidenceOutcome::IdentityMismatch => {
                resolve_evidence_flow::Event::ReachIdentityMismatch
            }
            ResolveEvidenceOutcome::InvalidAttestation => {
                resolve_evidence_flow::Event::ReachInvalidAttestation
            }
        };
        state = state
            .step(match_event)
            .expect("resolve_evidence_flow declares the matched refusal cell");
        state = state
            .step(resolve_evidence_flow::Event::Finalize)
            .expect("resolve_evidence_flow accepts Finalize from Finalizing");
        let terminal = state
            .step(reach_event)
            .expect("resolve_evidence_flow reaches its terminal state");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

pub(crate) fn effective_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok())
        .or_else(|| record.message_id())
}

fn attested_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok())
}

enum JudgedEvidenceError {
    IdentityMismatch,
    InvalidAttestation,
}

fn source_identity(record: &BridgeTransferRecord) -> (Option<BridgeWriteStep>, Option<BridgeTransactionIdentity>) {
    let burn_tx = record
        .burn_tx()
        .cloned()
        .or_else(|| record.burn().tx().cloned());
    let approve_tx = record.approve().tx().cloned();
    if let Some(tx) = burn_tx {
        (Some(BridgeWriteStep::Burn), Some(tx))
    } else if let Some(tx) = approve_tx {
        (Some(BridgeWriteStep::Approve), Some(tx))
    } else {
        (None, None)
    }
}

fn judge_record_evidence(
    record: &BridgeTransferRecord,
    asset: NativeUsdcAsset,
) -> Result<ResolvedRecordEvidence, JudgedEvidenceError> {
    let verified = VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        asset,
        record.amount(),
        record.recipient().clone(),
    )
    .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
    let recorded_message_id = record.message_id();
    let attested = attested_message_id(record);
    let effective_message_id = attested.or(recorded_message_id);
    let (source_step, source_tx) = source_identity(record);
    Ok(ResolvedRecordEvidence {
        verified,
        payer: record.payer().clone(),
        source_step,
        source_tx,
        recorded_message_id,
        attested_message_id: attested,
        effective_message_id,
    })
}

fn judge_observed_evidence(
    observed: &ObservedMessageEvidence<'_>,
    expectation: Option<&EvidenceExpectation<'_>>,
) -> Result<ResolvedMessageEvidence, JudgedEvidenceError> {
    let destination = observed.destination_domain.chain();
    let recipient = match destination {
        BridgeChain::SolanaMainnetBeta => {
            let Some(solana) = observed.solana_recipient else {
                return Err(JudgedEvidenceError::InvalidAttestation);
            };
            if solana.ata().bytes() != observed.mint_recipient {
                return Err(JudgedEvidenceError::IdentityMismatch);
            }
            BridgeRecipient::solana(solana.clone())
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?
        }
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            if observed.mint_recipient[..12].iter().any(|byte| *byte != 0) {
                return Err(JudgedEvidenceError::InvalidAttestation);
            }
            let mut address = [0u8; 20];
            address.copy_from_slice(&observed.mint_recipient[12..32]);
            let address = EvmAddress::from_bytes(address)
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
            BridgeRecipient::evm(destination, address)
                .map_err(|_| JudgedEvidenceError::InvalidAttestation)?
        }
    };
    let verified = VerifiedTransferFacts::new(
        observed.source_domain,
        observed.destination_domain,
        observed.asset.clone(),
        observed.amount,
        recipient,
    )
    .map_err(|_| JudgedEvidenceError::InvalidAttestation)?;
    if let Some(expectation) = expectation {
        if expectation
            .verified
            .is_some_and(|expected| expected != &verified)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
        if expectation
            .payer
            .is_some_and(|expected| expected != &observed.payer)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
        if expectation
            .message_id
            .is_some_and(|expected| expected != observed.message_id)
        {
            return Err(JudgedEvidenceError::IdentityMismatch);
        }
    }
    Ok(ResolvedMessageEvidence {
        verified,
        payer: observed.payer.clone(),
        message_id: observed.message_id,
    })
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusEvidenceClass {
    Matched,
    PendingVerification,
    Conflicting,
}

fn status_class(resolution: &StatusResolution) -> StatusEvidenceClass {
    if resolution.conflicting {
        return StatusEvidenceClass::Conflicting;
    }
    if !resolution.complete {
        return StatusEvidenceClass::PendingVerification;
    }
    if let Some(error) = resolution.error.as_ref() {
        if matches!(
            error.code(),
            BridgeErrorCode::InvalidAttestation | BridgeErrorCode::MessageMismatch
        ) {
            return StatusEvidenceClass::Conflicting;
        }
        if matches!(
            error.code(),
            BridgeErrorCode::SubmitUnknown
                | BridgeErrorCode::AttestationPending
                | BridgeErrorCode::AttestationRateLimited
                | BridgeErrorCode::ManualIntervention
        ) {
            return StatusEvidenceClass::PendingVerification;
        }
    }
    if matches!(
        resolution.report_status,
        BridgeTransferStatus::AttestationPending
            | BridgeTransferStatus::AttestationExpired
            | BridgeTransferStatus::BurnUnknown
            | BridgeTransferStatus::ReceiveUnknown
            | BridgeTransferStatus::SubmitUnknown
            | BridgeTransferStatus::ManualIntervention
    ) {
        return StatusEvidenceClass::PendingVerification;
    }
    StatusEvidenceClass::Matched
}

fn fact_value<'a>(record: &'a BridgeTransferRecord, key: &str) -> Option<&'a str> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == key)
        .map(LastKnownFact::value)
}

fn chain_tx_from_last_known(
    chain: BridgeChain,
    record: &BridgeTransferRecord,
    keys: &[&str],
) -> Option<BridgeTransactionIdentity> {
    for fact in record.last_known() {
        if keys.contains(&fact.key()) {
            if chain.evm_chain_id().is_some() {
                if let Ok(hash) = EvmTransactionHash::parse(fact.value()) {
                    if let Ok(tx) = BridgeTransactionIdentity::evm(chain, hash) {
                        return Some(tx);
                    }
                }
            } else if let Ok(signature) =
                uniclaviger_data::write::SignatureBytes::parse_base58(fact.value())
            {
                return Some(BridgeTransactionIdentity::solana(signature));
            }
        }
    }
    None
}

const DESTINATION_TX_FACT_KEYS: &[&str] = &["destinationThirdPartyTx", "destinationTx"];

/// Single private answer for destination credit evidence recorded on a durable
/// transfer. ResolveEvidence is the only owner of this judgement; the Host,
/// store and terminal never re-derive consumed/credit state from raw facts.
#[derive(Debug, Clone, PartialEq, Eq)]
enum DestinationCreditEvidence {
    NotConsumed,
    Credited(BridgeTransactionIdentity),
    CreditEvidenceMissingTransaction,
    ConsumedWithoutCreditEvidence,
}

fn judge_destination_credit_evidence(record: &BridgeTransferRecord) -> DestinationCreditEvidence {
    if fact_value(record, "destinationConsumed") != Some("true") {
        return DestinationCreditEvidence::NotConsumed;
    }
    if fact_value(record, "destinationCreditEvidence") != Some("true") {
        return DestinationCreditEvidence::ConsumedWithoutCreditEvidence;
    }
    match chain_tx_from_last_known(
        record.route().destination(),
        record,
        DESTINATION_TX_FACT_KEYS,
    ) {
        Some(tx) => DestinationCreditEvidence::Credited(tx),
        None => DestinationCreditEvidence::CreditEvidenceMissingTransaction,
    }
}

fn record_with_attested_message_fact(
    record: &BridgeTransferRecord,
    message_id: MessageId,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let fact = LastKnownFact::new("attestedMessageId", message_id.to_hex(), now).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "record the canonical attested message identity",
        )
    })?;
    let mut facts = record.last_known().to_vec();
    if let Some(existing) = facts
        .iter_mut()
        .find(|entry| entry.key() == "attestedMessageId")
    {
        *existing = fact;
    } else {
        facts.push(fact);
    }
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        record.status(),
        record.next_step(),
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        facts,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with the attested message fact",
        )
    })
}

fn rebuild_with_confirmed_approve(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_approve = record.approve();
    let approve = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Approve,
        BridgeStepState::Confirmed,
        Some(tx),
        current_approve.current_preview_digest(),
        current_approve.preview_revision(),
        current_approve.record_revision(),
        current_approve.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed approve step",
        )
    })?;
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        BridgeTransferStatus::ApproveConfirmed,
        BridgeNextStep::Burn,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        approve,
        record.burn().clone(),
        record.receive().clone(),
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with confirmed approve facts",
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn rebuild_with_confirmed_burn(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    message_id: MessageId,
    verified: Option<VerifiedTransferFacts>,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    last_known: Vec<LastKnownFact>,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_burn = record.burn();
    let burn = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(tx.clone()),
        current_burn.current_preview_digest(),
        current_burn.preview_revision(),
        current_burn.record_revision(),
        current_burn.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed burn step",
        )
    })?;
    let verified = verified.or_else(|| record.verified().cloned());
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        Some(tx),
        Some(message_id),
        verified,
        record.approve().clone(),
        burn,
        record.receive().clone(),
        last_known,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with confirmed burn facts",
        )
    })
}

fn rebuild_status_only(
    record: &BridgeTransferRecord,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record status",
        )
    })
}

fn rebuild_with_confirmed_receive(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_receive = record.receive();
    let receive = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Receive,
        BridgeStepState::Confirmed,
        Some(tx),
        current_receive.current_preview_digest(),
        current_receive.preview_revision(),
        current_receive.record_revision(),
        current_receive.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed receive step",
        )
    })?;
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        receive,
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with destination completion",
        )
    })
}

uniclaviger_kernel::machine! {
    /// RefreshProof operation: Lookup then Proof answers whether one refreshed
    /// proof for the same transfer is Ready, Pending, Expired, RateLimited or
    /// InvalidProof. It never grants signing or broadcasting authority and
    /// never queries more than the original transfer's Iris record. Every
    /// other cell is an explicit reject returning `None` with no self-loop.
    pub refresh_proof_flow {
        initial: Requested;
        states { Requested, Refreshing }
        terminal { Ready, Pending, Expired, RateLimited, InvalidProof }
        events { Begin, Ready, Pending, Expired, RateLimited, InvalidProof }
        open {}
        transitions {
            Requested { Begin => Refreshing }
            Refreshing {
                Ready => Ready,
                Pending => Pending,
                Expired => Expired,
                RateLimited => RateLimited,
                InvalidProof => InvalidProof,
            }
        }
        reject {
            Requested { Ready, Pending, Expired, RateLimited, InvalidProof }
            Refreshing { Begin }
        }
    }
}

/// Declared input for one RefreshProof call: the durable record and the
/// current-round proof observation for that same transfer.
#[derive(Debug, Clone)]
pub struct RefreshProofInput<'a> {
    pub record: &'a BridgeTransferRecord,
    pub evidence: &'a ObservedProofEvidence<'a>,
}

/// Shared proof-refresh answer used by status/resume/reattest inspection and
/// by receive proof qualification. It carries only public progress/status
/// facts and never grants signing or broadcasting authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshProofAnswer {
    pub proof_state: ProofEvidenceState,
    pub report_status: BridgeTransferStatus,
    pub report_next_step: BridgeNextStep,
    pub report_error: Option<BridgeError>,
    pub receive_error: Option<BridgeError>,
    pub conflicting: bool,
}

impl RefreshProofAnswer {
    pub fn is_ready(&self) -> bool {
        self.proof_state == ProofEvidenceState::Ready
    }

    pub fn is_expired(&self) -> bool {
        matches!(
            self.proof_state,
            ProofEvidenceState::Expired | ProofEvidenceState::FastExpired
        )
    }
}

/// Typed answer of the single RefreshProof operation. Every outcome carries
/// the shared answer; the variant names the proof qualification class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshProofOutcome {
    Ready(RefreshProofAnswer),
    Pending(RefreshProofAnswer),
    Expired(RefreshProofAnswer),
    RateLimited(RefreshProofAnswer),
    InvalidProof(RefreshProofAnswer),
}

impl RefreshProofOutcome {
    pub fn terminal_state(&self) -> refresh_proof_flow::State {
        match self {
            Self::Ready(_) => refresh_proof_flow::State::Ready,
            Self::Pending(_) => refresh_proof_flow::State::Pending,
            Self::Expired(_) => refresh_proof_flow::State::Expired,
            Self::RateLimited(_) => refresh_proof_flow::State::RateLimited,
            Self::InvalidProof(_) => refresh_proof_flow::State::InvalidProof,
        }
    }

    pub fn answer(&self) -> &RefreshProofAnswer {
        match self {
            Self::Ready(answer)
            | Self::Pending(answer)
            | Self::Expired(answer)
            | Self::RateLimited(answer)
            | Self::InvalidProof(answer) => answer,
        }
    }
}

/// The single public RefreshProof operation handle. Proof eligibility,
/// expiry, rate-limit and invalid-proof outcomes for the original transfer
/// are judged only here; no outcome carries sign or send permission.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RefreshProofTask;

impl RefreshProofTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: RefreshProofInput<'_>) -> RefreshProofOutcome {
        let state = refresh_proof_flow::State::Requested
            .step(refresh_proof_flow::Event::Begin)
            .expect("refresh_proof_flow accepts Begin from Requested");
        let answer = judge_refresh_proof(input.record, input.evidence);
        let outcome = match answer.proof_state {
            ProofEvidenceState::Ready => RefreshProofOutcome::Ready(answer),
            ProofEvidenceState::Pending => RefreshProofOutcome::Pending(answer),
            ProofEvidenceState::Expired | ProofEvidenceState::FastExpired => {
                RefreshProofOutcome::Expired(answer)
            }
            ProofEvidenceState::RateLimited => RefreshProofOutcome::RateLimited(answer),
            ProofEvidenceState::Unavailable | ProofEvidenceState::Refused => {
                RefreshProofOutcome::InvalidProof(answer)
            }
        };
        let event = match outcome.terminal_state() {
            refresh_proof_flow::State::Ready => refresh_proof_flow::Event::Ready,
            refresh_proof_flow::State::Pending => refresh_proof_flow::Event::Pending,
            refresh_proof_flow::State::Expired => refresh_proof_flow::Event::Expired,
            refresh_proof_flow::State::RateLimited => refresh_proof_flow::Event::RateLimited,
            refresh_proof_flow::State::InvalidProof => refresh_proof_flow::Event::InvalidProof,
            other => panic!("unexpected RefreshProof terminal {other:?}"),
        };
        let terminal = state
            .step(event)
            .expect("refresh_proof_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn judge_refresh_proof(
    record: &BridgeTransferRecord,
    evidence: &ObservedProofEvidence<'_>,
) -> RefreshProofAnswer {
    let proof_id = evidence.rebound_message_id.or_else(|| {
        evidence
            .attestation
            .as_ref()
            .map(|attestation| attestation.message_id())
    });
    let identity_mismatch = match proof_id {
        Some(id) if evidence.rebound_message_id != Some(id) => {
            let effective = effective_message_id(record);
            effective != Some(id) && record.message_id() != Some(id)
        }
        _ => false,
    };
    let state = if identity_mismatch {
        ProofEvidenceState::Refused
    } else {
        evidence.state
    };
    let receive_error = match state {
        ProofEvidenceState::Pending => Some(bridge_error(
            BridgeErrorCode::AttestationPending,
            BridgeStage::Receive,
            true,
            "wait for the Iris attestation or query status later",
        )),
        ProofEvidenceState::Expired | ProofEvidenceState::FastExpired => Some(bridge_error(
            BridgeErrorCode::AttestationExpired,
            BridgeStage::Receive,
            false,
            "request a fresh attestation from Iris before receive",
        )),
        ProofEvidenceState::RateLimited => Some(bridge_error(
            BridgeErrorCode::AttestationRateLimited,
            BridgeStage::Receive,
            true,
            "wait for Iris rate limiting to clear and retry status",
        )),
        ProofEvidenceState::Unavailable => Some(bridge_error(
            BridgeErrorCode::ManualIntervention,
            BridgeStage::Receive,
            true,
            "inspect the Iris endpoint manually; progress is preserved",
        )),
        ProofEvidenceState::Refused => Some(bridge_error(
            BridgeErrorCode::InvalidAttestation,
            BridgeStage::Receive,
            false,
            "fix the Iris attestation request before retrying",
        )),
        ProofEvidenceState::Ready => None,
    };
    let (report_status, report_next_step, report_error, conflicting) = match state {
        ProofEvidenceState::Ready => (
            BridgeTransferStatus::AttestationReady,
            BridgeNextStep::Receive,
            None,
            false,
        ),
        ProofEvidenceState::Pending => (
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            None,
            false,
        ),
        ProofEvidenceState::Expired | ProofEvidenceState::FastExpired => (
            BridgeTransferStatus::AttestationExpired,
            BridgeNextStep::RequestReattestation,
            None,
            false,
        ),
        ProofEvidenceState::RateLimited => (
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            Some(bridge_error(
                BridgeErrorCode::AttestationRateLimited,
                BridgeStage::Status,
                true,
                "wait for Iris rate limiting to clear; keep the burn record and retry",
            )),
            false,
        ),
        ProofEvidenceState::Unavailable => (
            BridgeTransferStatus::ManualIntervention,
            BridgeNextStep::ManualIntervention,
            Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                true,
                "inspect the Iris endpoint and source facts manually; progress is preserved",
            )),
            false,
        ),
        ProofEvidenceState::Refused => (
            BridgeTransferStatus::ManualIntervention,
            BridgeNextStep::ManualIntervention,
            Some(bridge_error(
                BridgeErrorCode::InvalidAttestation,
                BridgeStage::Status,
                false,
                "fix the attestation request or message binding before retrying",
            )),
            true,
        ),
    };
    RefreshProofAnswer {
        proof_state: state,
        report_status,
        report_next_step,
        report_error,
        receive_error,
        conflicting,
    }
}

uniclaviger_kernel::machine! {
    /// InspectTransfer operation: Lookup then optional Source, Proof and
    /// Destination observations answer transfer progress, whole-transfer
    /// status and next-step recommendation. Both lookup kinds and all
    /// read-only status/resume/reattest and receive evidence views consume
    /// the same answer. Every other cell is an explicit reject returning
    /// `None` with no self-loop.
    pub inspect_transfer_flow {
        initial: Requested;
        states { Requested, Inspecting }
        terminal { Progress, Partial, ManualIntervention, NotFound, AmbiguousSource }
        events {
            Begin, Progress, Partial, ManualIntervention, NotFound, AmbiguousSource
        }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Progress => Progress,
                Partial => Partial,
                ManualIntervention => ManualIntervention,
                NotFound => NotFound,
                AmbiguousSource => AmbiguousSource,
            }
        }
        reject {
            Requested { Progress, Partial, ManualIntervention, NotFound, AmbiguousSource }
            Inspecting { Begin }
        }
    }
}

/// Declared input for one InspectTransfer call. `Inspect` carries the durable
/// record and current-round observations for the optional Source/Proof/
/// Destination permits; `NotFound` and `AmbiguousSource` carry lookup
/// refusals without guessing a record.
#[derive(Debug, Clone)]
pub enum InspectTransferInput<'a> {
    Inspect {
        record: &'a BridgeTransferRecord,
        source: Option<&'a ObservedSourceEvidence<'a>>,
        proof: Option<&'a ObservedProofEvidence<'a>>,
        destination: Option<ObservedDestinationEvidence>,
        now: Timestamp,
    },
    NotFound,
    AmbiguousSource,
}

/// InspectTransfer answer: progress, whole-transfer status, recommended next
/// step, ordered record transitions and the shared proof answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectTransferAnswer {
    pub complete: bool,
    pub proof_request: Option<ProofQueryRequest>,
    pub destination_query: Option<BridgeTransactionIdentity>,
    pub record_transitions: Vec<RecordTransition>,
    pub report_status: BridgeTransferStatus,
    pub next_step: BridgeNextStep,
    pub step_result: BridgeStepResult,
    pub submitted: SubmittedState,
    pub error: Option<BridgeError>,
    pub warnings: Vec<String>,
    pub source_tx: Option<BridgeTransactionIdentity>,
    pub destination_tx: Option<BridgeTransactionIdentity>,
    pub attestation: Option<IrisAttestation>,
    pub message_id: Option<MessageId>,
    pub conflicting: bool,
    pub proof: Option<RefreshProofAnswer>,
}

/// Typed answer of the single InspectTransfer operation. Every inspect
/// outcome carries the shared answer; NotFound and AmbiguousSource are named
/// lookup refusals with no guessed record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectTransferOutcome {
    Progress(InspectTransferAnswer),
    Partial(InspectTransferAnswer),
    ManualIntervention(InspectTransferAnswer),
    NotFound,
    AmbiguousSource,
}

impl InspectTransferOutcome {
    pub fn terminal_state(&self) -> inspect_transfer_flow::State {
        match self {
            Self::Progress(_) => inspect_transfer_flow::State::Progress,
            Self::Partial(_) => inspect_transfer_flow::State::Partial,
            Self::ManualIntervention(_) => inspect_transfer_flow::State::ManualIntervention,
            Self::NotFound => inspect_transfer_flow::State::NotFound,
            Self::AmbiguousSource => inspect_transfer_flow::State::AmbiguousSource,
        }
    }

    pub fn answer(&self) -> Option<&InspectTransferAnswer> {
        match self {
            Self::Progress(answer)
            | Self::Partial(answer)
            | Self::ManualIntervention(answer) => Some(answer),
            Self::NotFound | Self::AmbiguousSource => None,
        }
    }

    pub fn into_answer(self) -> Option<InspectTransferAnswer> {
        match self {
            Self::Progress(answer)
            | Self::Partial(answer)
            | Self::ManualIntervention(answer) => Some(answer),
            Self::NotFound | Self::AmbiguousSource => None,
        }
    }
}

/// The single public InspectTransfer operation handle. Progress, whole
/// transfer status, next recommendation and proof/status evidence answers
/// are judged only here for both lookup kinds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct InspectTransferTask;

impl InspectTransferTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: InspectTransferInput<'_>) -> InspectTransferOutcome {
        let state = inspect_transfer_flow::State::Requested
            .step(inspect_transfer_flow::Event::Begin)
            .expect("inspect_transfer_flow accepts Begin from Requested");
        let outcome = match input {
            InspectTransferInput::NotFound => InspectTransferOutcome::NotFound,
            InspectTransferInput::AmbiguousSource => InspectTransferOutcome::AmbiguousSource,
            InspectTransferInput::Inspect {
                record,
                source,
                proof,
                destination,
                now,
            } => {
                let answer = judge_inspect_transfer(record, source, proof, destination, now);
                if answer.report_status == BridgeTransferStatus::ManualIntervention
                    || answer.next_step == BridgeNextStep::ManualIntervention
                    || answer
                        .error
                        .as_ref()
                        .is_some_and(|error| error.code() == BridgeErrorCode::ManualIntervention)
                {
                    InspectTransferOutcome::ManualIntervention(answer)
                } else if !answer.complete {
                    InspectTransferOutcome::Partial(answer)
                } else {
                    InspectTransferOutcome::Progress(answer)
                }
            }
        };
        let event = match outcome.terminal_state() {
            inspect_transfer_flow::State::Progress => inspect_transfer_flow::Event::Progress,
            inspect_transfer_flow::State::Partial => inspect_transfer_flow::Event::Partial,
            inspect_transfer_flow::State::ManualIntervention => {
                inspect_transfer_flow::Event::ManualIntervention
            }
            inspect_transfer_flow::State::NotFound => inspect_transfer_flow::Event::NotFound,
            inspect_transfer_flow::State::AmbiguousSource => {
                inspect_transfer_flow::Event::AmbiguousSource
            }
            other => panic!("unexpected InspectTransfer terminal {other:?}"),
        };
        let terminal = state
            .step(event)
            .expect("inspect_transfer_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn judge_inspect_transfer(
    record: &BridgeTransferRecord,
    source: Option<&ObservedSourceEvidence<'_>>,
    proof: Option<&ObservedProofEvidence<'_>>,
    destination: Option<ObservedDestinationEvidence>,
    now: Timestamp,
) -> InspectTransferAnswer {
    let (resolution, proof_answer) = judge_status(record, source, proof, destination, now);
    InspectTransferAnswer {
        complete: resolution.complete,
        proof_request: resolution.proof_request,
        destination_query: resolution.destination_query,
        record_transitions: resolution.record_transitions,
        report_status: resolution.report_status,
        next_step: resolution.next_step,
        step_result: resolution.step_result,
        submitted: resolution.submitted,
        error: resolution.error,
        warnings: resolution.warnings,
        source_tx: resolution.source_tx,
        destination_tx: resolution.destination_tx,
        attestation: resolution.attestation,
        message_id: resolution.message_id,
        conflicting: resolution.conflicting,
        proof: proof_answer,
    }
}

#[allow(clippy::too_many_arguments)]
fn judge_status(
    initial_record: &BridgeTransferRecord,
    source: Option<&ObservedSourceEvidence<'_>>,
    proof: Option<&ObservedProofEvidence<'_>>,
    destination: Option<ObservedDestinationEvidence>,
    now: Timestamp,
) -> (StatusResolution, Option<RefreshProofAnswer>) {
    let mut record = initial_record.clone();
    let mut transitions: Vec<RecordTransition> = Vec::new();
    let mut proof_answer: Option<RefreshProofAnswer> = None;
    let (selected_source_step, source_tx) = source_identity(&record);
    let source_step = source.map(|observation| observation.step).or(selected_source_step);
    let source_state = source.map(|observation| observation.state);
    let mut destination_tx = record.receive().tx().cloned();
    let mut attestation_field: Option<IrisAttestation> = None;
    let mut next_step = record.next_step();
    let mut step_result = BridgeStepResult::Pending;
    let mut submitted = SubmittedState::False;
    let mut report_status = record.status();
    let mut destination_pending_resolved = false;
    let mut approve_failed_reconciled = false;
    let mut warnings: Vec<String> = Vec::new();
    let mut error: Option<BridgeError> = None;
    let mut conflicting = false;

    if let (Some(step), Some(observation)) = (source_step, source) {
        match step {
            BridgeWriteStep::Approve => match observation.state {
                SourceEvidenceState::Confirmed => {
                    if let Some(tx) = source_tx.clone() {
                        let needs_reconcile = record.approve().state()
                            != BridgeStepState::Confirmed
                            || record.approve().tx() != Some(&tx)
                            || record.status() != BridgeTransferStatus::ApproveConfirmed
                            || record.next_step() != BridgeNextStep::Burn;
                        if needs_reconcile
                            && let Ok(next_record) =
                                rebuild_with_confirmed_approve(&record, tx, now)
                        {
                            transitions.push(RecordTransition {
                                record: next_record.clone(),
                                observed_at: now,
                            });
                            record = next_record;
                        }
                    }
                    report_status = BridgeTransferStatus::ApproveConfirmed;
                    next_step = BridgeNextStep::Burn;
                    step_result = BridgeStepResult::Confirmed;
                    submitted = SubmittedState::True;
                    error = None;
                }
                SourceEvidenceState::Failed => {
                    step_result = BridgeStepResult::Failed;
                    next_step = BridgeNextStep::FixInput;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::Failed;
                    error = observation.receipt_error.cloned();
                    approve_failed_reconciled = true;
                }
                SourceEvidenceState::Pending => {
                    report_status = BridgeTransferStatus::ManualIntervention;
                    next_step = BridgeNextStep::ManualIntervention;
                    step_result = BridgeStepResult::Unknown;
                    submitted = SubmittedState::Unknown;
                    error = Some(bridge_error(
                        BridgeErrorCode::SubmitUnknown,
                        BridgeStage::Approve,
                        true,
                        "query the approve transaction receipt again; never re-sign or re-send",
                    ));
                }
                SourceEvidenceState::Unknown => {
                    report_status = BridgeTransferStatus::ManualIntervention;
                    next_step = BridgeNextStep::ManualIntervention;
                    step_result = BridgeStepResult::Unknown;
                    submitted = SubmittedState::Unknown;
                    error = observation.receipt_error.cloned();
                }
            },
            BridgeWriteStep::Burn => match observation.state {
                SourceEvidenceState::Pending => {
                    step_result = BridgeStepResult::Pending;
                    next_step = BridgeNextStep::CheckStatus;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnConfirmed;
                    warnings.push(
                        "source burn transaction is not yet confirmed; keep querying".to_string(),
                    );
                }
                SourceEvidenceState::Failed => {
                    step_result = BridgeStepResult::Failed;
                    next_step = BridgeNextStep::Burn;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnFailed;
                    error = observation.receipt_error.cloned();
                }
                SourceEvidenceState::Unknown => {
                    step_result = BridgeStepResult::Unknown;
                    next_step = BridgeNextStep::CheckStatus;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnUnknown;
                    error = observation.receipt_error.cloned();
                }
                SourceEvidenceState::Confirmed => {}
            },
            BridgeWriteStep::Receive => {}
        }
    }

    if matches!(source_step, Some(BridgeWriteStep::Burn))
        && let Some(observation) = source
        && matches!(observation.state, SourceEvidenceState::Confirmed)
    {
        if let Some(tx) = source_tx.clone()
            && let Some(message_id) = observation.message_id
        {
            if record.message_id().is_some_and(|recorded| recorded != message_id) {
                conflicting = true;
            }
            let needs_reconcile = record.burn().state() != BridgeStepState::Confirmed
                || record.burn().tx() != Some(&tx)
                || record.burn_tx() != Some(&tx)
                || record.message_id() != Some(message_id)
                || observation
                    .verified
                    .is_some_and(|verified| record.verified() != Some(verified));
            if needs_reconcile
                && record.receive().state() != BridgeStepState::Confirmed
                && !matches!(
                    record.status(),
                    BridgeTransferStatus::Completed | BridgeTransferStatus::ManualIntervention
                )
            {
                let verified = observation.verified.cloned();
                if let Ok(next_record) = rebuild_with_confirmed_burn(
                    &record,
                    tx,
                    message_id,
                    verified,
                    BridgeTransferStatus::BurnConfirmed,
                    BridgeNextStep::WaitForAttestation,
                    record.last_known().to_vec(),
                    now,
                ) {
                    transitions.push(RecordTransition {
                        record: next_record.clone(),
                        observed_at: now,
                    });
                    record = next_record;
                }
            }
        }
    }

    let credit_evidence = judge_destination_credit_evidence(&record);
    let consumed = !matches!(credit_evidence, DestinationCreditEvidence::NotConsumed);
    let credited_tx = match &credit_evidence {
        DestinationCreditEvidence::Credited(tx) => Some(tx.clone()),
        _ => None,
    };
    match &credit_evidence {
        DestinationCreditEvidence::NotConsumed => {}
        DestinationCreditEvidence::Credited(tx) => {
            destination_tx = Some(tx.clone());
            submitted = SubmittedState::True;
            step_result = BridgeStepResult::Completed;
            next_step = BridgeNextStep::Complete;
            if let Ok(next_record) = rebuild_with_confirmed_receive(
                &record,
                tx.clone(),
                BridgeTransferStatus::Completed,
                BridgeNextStep::Complete,
                now,
            ) {
                transitions.push(RecordTransition {
                    record: next_record.clone(),
                    observed_at: now,
                });
                record = next_record;
            }
            warnings.push(
                "message already consumed on the destination chain by a third party; verified destination credit evidence; do not resend".to_string(),
            );
        }
        DestinationCreditEvidence::CreditEvidenceMissingTransaction
        | DestinationCreditEvidence::ConsumedWithoutCreditEvidence => {
            if matches!(
                &credit_evidence,
                DestinationCreditEvidence::CreditEvidenceMissingTransaction
            ) {
                conflicting = true;
            }
            report_status = BridgeTransferStatus::ManualIntervention;
            step_result = BridgeStepResult::Pending;
            next_step = BridgeNextStep::ManualIntervention;
            warnings.push(
                "message already consumed but destination credit evidence is missing; verify manually".to_string(),
            );
            error = Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                false,
                "verify the destination credit evidence manually; never resend a consumed message",
            ));
        }
    }

    let completed_final = record.status() == BridgeTransferStatus::Completed && error.is_none();
    if completed_final {
        step_result = BridgeStepResult::Completed;
        next_step = BridgeNextStep::Complete;
        destination_tx = record.receive().tx().cloned();
        if destination_tx.is_none() {
            destination_tx = credited_tx.or_else(|| {
                chain_tx_from_last_known(
                    record.route().destination(),
                    &record,
                    DESTINATION_TX_FACT_KEYS,
                )
            });
        }
        submitted = SubmittedState::True;
    }

    let mut proof_request = None;
    if !completed_final
        && !consumed
        && (matches!(
            source_state,
            None | Some(SourceEvidenceState::Confirmed)
        ))
    {
        if let (Some(tx), Some(message_id)) = (source_tx.clone(), effective_message_id(&record)) {
            if record.burn().state() == BridgeStepState::Confirmed
                || matches!(source_state, Some(SourceEvidenceState::Confirmed))
            {
                proof_request = Some(ProofQueryRequest {
                    transaction: tx,
                    message_id,
                    observed_block: source.and_then(|observation| observation.block_number),
                });
            }
        }
    }

    let destination_query = if record.receive().state() == BridgeStepState::SubmitUnknown {
        record.receive().tx().cloned()
    } else {
        None
    };

    if let Some(request) = proof_request.as_ref() {
        let Some(proof_evidence) = proof else {
            return (
                StatusResolution {
                    complete: false,
                    proof_request: Some(request.clone()),
                    destination_query,
                    record_transitions: transitions,
                    report_status,
                    next_step,
                    step_result,
                    submitted,
                    error,
                    warnings,
                    source_tx,
                    destination_tx,
                    attestation: attestation_field,
                    message_id: effective_message_id(&record),
                    conflicting,
                },
                proof_answer,
            );
        };
        if let Some(canonical_id) = proof_evidence.rebound_message_id {
            if let Ok(rebound) =
                record_with_attested_message_fact(&record, canonical_id, proof_evidence.observed_at)
            {
                transitions.push(RecordTransition {
                    record: rebound.clone(),
                    observed_at: proof_evidence.observed_at,
                });
                record = rebound;
            }
        }
        attestation_field = proof_evidence.attestation.cloned();
        let refresh = judge_refresh_proof(&record, proof_evidence);
        let status = refresh.report_status;
        let step_next = refresh.report_next_step;
        let query_error = refresh.report_error.clone();
        let proof_ready = refresh.is_ready();
        let proof_conflicting = refresh.conflicting;
        proof_answer = Some(refresh);
        report_status = status;
        if matches!(source_state, Some(SourceEvidenceState::Confirmed)) {
            if let Ok(next_record) =
                rebuild_status_only(&record, status, step_next, proof_evidence.observed_at)
            {
                transitions.push(RecordTransition {
                    record: next_record.clone(),
                    observed_at: proof_evidence.observed_at,
                });
                record = next_record;
            }
        }
        if !consumed {
            if proof_ready {
                if record.receive().state() == BridgeStepState::NotStarted {
                    step_result = BridgeStepResult::Pending;
                    next_step = BridgeNextStep::Receive;
                } else {
                    step_result = BridgeStepResult::Simulated;
                    next_step = BridgeNextStep::Receive;
                }
            } else {
                step_result = BridgeStepResult::Pending;
                next_step = step_next;
            }
            if let Some(query_error) = query_error {
                error = Some(query_error);
            }
        }
        if proof_conflicting {
            conflicting = true;
        }
    }

    if let Some(query_tx) = destination_query.as_ref() {
        let Some(destination_evidence) = destination else {
            return (
                StatusResolution {
                    complete: false,
                    proof_request: None,
                    destination_query: Some(query_tx.clone()),
                    record_transitions: transitions,
                    report_status,
                    next_step,
                    step_result,
                    submitted,
                    error,
                    warnings,
                    source_tx,
                    destination_tx,
                    attestation: attestation_field,
                    message_id: effective_message_id(&record),
                    conflicting,
                },
                proof_answer,
            );
        };
        if record.receive().state() == BridgeStepState::SubmitUnknown {
            if let Some(tx) = record.receive().tx().cloned() {
                match destination_evidence.state {
                    SourceEvidenceState::Confirmed => {
                        if let Ok(next_record) = rebuild_with_confirmed_receive(
                            &record,
                            tx.clone(),
                            BridgeTransferStatus::Completed,
                            BridgeNextStep::Complete,
                            now,
                        ) {
                            transitions.push(RecordTransition {
                                record: next_record.clone(),
                                observed_at: now,
                            });
                            record = next_record;
                        }
                        destination_tx = Some(tx);
                        submitted = SubmittedState::True;
                        step_result = BridgeStepResult::Completed;
                        next_step = BridgeNextStep::Complete;
                        report_status = BridgeTransferStatus::Completed;
                        error = None;
                        destination_pending_resolved = true;
                    }
                    SourceEvidenceState::Failed => {
                        destination_pending_resolved = true;
                        report_status = BridgeTransferStatus::ReceiveFailed;
                        step_result = BridgeStepResult::Failed;
                        next_step = BridgeNextStep::Receive;
                        submitted = SubmittedState::True;
                        error = Some(bridge_error(
                            BridgeErrorCode::SimulationFailed,
                            BridgeStage::Status,
                            false,
                            "the submitted destination transaction failed on-chain",
                        ));
                    }
                    SourceEvidenceState::Pending => {
                        report_status = BridgeTransferStatus::ReceiveUnknown;
                        step_result = BridgeStepResult::Pending;
                        next_step = BridgeNextStep::CheckStatus;
                        submitted = SubmittedState::True;
                        error = None;
                        destination_pending_resolved = true;
                    }
                    SourceEvidenceState::Unknown => {}
                }
            }
        }
    }

    match record.receive().state() {
        BridgeStepState::Confirmed => {
            step_result = BridgeStepResult::Completed;
            submitted = SubmittedState::True;
            next_step = BridgeNextStep::Complete;
            destination_tx = record.receive().tx().cloned();
        }
        BridgeStepState::SubmitUnknown => {
            if report_status != BridgeTransferStatus::Completed {
                report_status = BridgeTransferStatus::ReceiveUnknown;
            }
            if !destination_pending_resolved && error.is_none() {
                step_result = BridgeStepResult::Unknown;
                submitted = SubmittedState::Unknown;
                next_step = BridgeNextStep::CheckStatus;
                error = Some(bridge_error(
                    BridgeErrorCode::SubmitUnknown,
                    BridgeStage::Receive,
                    true,
                    "query the destination transaction status first; never resend or re-burn",
                ));
            }
        }
        BridgeStepState::Failed | BridgeStepState::Rejected => {
            report_status = BridgeTransferStatus::ReceiveFailed;
            step_result = BridgeStepResult::Failed;
            next_step = BridgeNextStep::Receive;
        }
        BridgeStepState::Simulated => {
            if error.is_none() {
                report_status = BridgeTransferStatus::ReceiveSimulated;
                step_result = BridgeStepResult::Simulated;
                next_step = BridgeNextStep::Receive;
            }
        }
        _ => {}
    }
    match record.burn().state() {
        BridgeStepState::SubmitUnknown if error.is_none() => {
            report_status = BridgeTransferStatus::BurnUnknown;
            step_result = BridgeStepResult::Unknown;
            submitted = SubmittedState::Unknown;
            next_step = BridgeNextStep::CheckStatus;
            error = Some(bridge_error(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Burn,
                true,
                "query the source transaction status first; never automatically re-burn",
            ));
        }
        BridgeStepState::Confirmed
            if matches!(source_state, Some(SourceEvidenceState::Pending)) =>
        {
            submitted = SubmittedState::True;
        }
        _ => {}
    }
    if record.status() == BridgeTransferStatus::ManualIntervention && !approve_failed_reconciled {
        report_status = BridgeTransferStatus::ManualIntervention;
        next_step = BridgeNextStep::ManualIntervention;
        if error.is_none() {
            error = Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                false,
                "follow the manual intervention guidance; no automatic refund exists",
            ));
        }
    }
    if record.status() == BridgeTransferStatus::Completed && error.is_none() {
        report_status = BridgeTransferStatus::Completed;
    }

    (
        StatusResolution {
            complete: true,
            proof_request: None,
            destination_query: None,
            record_transitions: transitions,
            report_status,
            next_step,
            step_result,
            submitted,
            error,
            warnings,
            source_tx,
            destination_tx,
            attestation: attestation_field,
            message_id: effective_message_id(&record),
            conflicting,
        },
        proof_answer,
    )
}

fn legitimate_self(
    state: bridge_attestation_flow::State,
    event: bridge_attestation_flow::Event,
) -> bool {
    matches!(
        (state, event),
        (
            bridge_attestation_flow::State::Pending,
            bridge_attestation_flow::Event::PendingAnswer
        ) | (
            bridge_attestation_flow::State::Expired,
            bridge_attestation_flow::Event::ExpiredAnswer
        ) | (
            bridge_attestation_flow::State::Ready,
            bridge_attestation_flow::Event::ReadyAnswer
        ) | (
            bridge_attestation_flow::State::RateLimited,
            bridge_attestation_flow::Event::RateLimitedAnswer
        )
    )
}

/// Attestation status session. Every non-ready answer carries its explicit
/// reason in the frozen `IrisAttestation`; unavailable facts lead to terminal
/// manual intervention and never guess ready or completed.
#[derive(Debug, Clone)]
pub struct BridgeAttestationSession {
    state: bridge_attestation_flow::State,
    last_error: Option<BridgeError>,
    contract_errors: Vec<BridgeError>,
}

impl Default for BridgeAttestationSession {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeAttestationSession {
    pub fn new() -> Self {
        Self {
            state: bridge_attestation_flow::State::Awaiting,
            last_error: None,
            contract_errors: Vec::new(),
        }
    }

    pub fn state(&self) -> bridge_attestation_flow::State {
        self.state
    }

    pub fn last_error(&self) -> Option<&BridgeError> {
        self.last_error.as_ref()
    }

    pub fn contract_errors(&self) -> &[BridgeError] {
        &self.contract_errors
    }

    fn record_contract_error(&mut self) -> Result<bridge_attestation_flow::State, BridgeError> {
        let error = contract_violation();
        self.contract_errors.push(error.clone());
        self.last_error = Some(error.clone());
        Err(error)
    }

    /// Advance with one typed attestation answer. A status refresh self-loop
    /// for the same non-ready status is accepted; any other undeclared
    /// transition records a contract violation and never changes state.
    pub fn advance(
        &mut self,
        attestation: &IrisAttestation,
    ) -> Result<bridge_attestation_flow::State, BridgeError> {
        let event = match attestation.status() {
            IrisAttestationStatus::Pending => bridge_attestation_flow::Event::PendingAnswer,
            IrisAttestationStatus::Ready => bridge_attestation_flow::Event::ReadyAnswer,
            IrisAttestationStatus::Expired | IrisAttestationStatus::FastExpired => {
                bridge_attestation_flow::Event::ExpiredAnswer
            }
            IrisAttestationStatus::RateLimited => bridge_attestation_flow::Event::RateLimitedAnswer,
            IrisAttestationStatus::Unavailable => bridge_attestation_flow::Event::UnavailableAnswer,
        };
        self.advance_event(event, None)
    }

    fn advance_event(
        &mut self,
        event: bridge_attestation_flow::Event,
        error: Option<BridgeError>,
    ) -> Result<bridge_attestation_flow::State, BridgeError> {
        if matches!(
            self.state,
            bridge_attestation_flow::State::ManualIntervention
        ) {
            return self.record_contract_error();
        }
        let Some(next) = self.state.step(event) else {
            return self.record_contract_error();
        };
        if next == self.state && !legitimate_self(self.state, event) {
            return self.record_contract_error();
        }
        self.state = next;
        self.last_error = error;
        Ok(self.state)
    }

    /// Explicitly request a fresh attestation from the public attestation
    /// service. This is allowed only after an expired attestation and returns
    /// to awaiting the answer; it never produces any chain operation.
    pub fn request_reattest(&mut self) -> Result<bridge_attestation_flow::State, BridgeError> {
        if matches!(
            self.state,
            bridge_attestation_flow::State::ManualIntervention
        ) {
            return self.record_contract_error();
        }
        if self.state != bridge_attestation_flow::State::Expired {
            let error = if matches!(
                self.state,
                bridge_attestation_flow::State::Pending
                    | bridge_attestation_flow::State::RateLimited
            ) {
                bridge_error(
                    BridgeErrorCode::AttestationPending,
                    BridgeStage::Attest,
                    true,
                    "wait for the attestation answer before requesting a fresh attestation",
                )
            } else {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Attest,
                    false,
                    "request reattestation only after the attestation has expired",
                )
            };
            self.last_error = Some(error.clone());
            return Err(error);
        }
        self.advance_event(bridge_attestation_flow::Event::ReattestRequested, None)
    }

    /// Next step implied by the attestation state. Reattestation and waiting
    /// never request a burn or a receive.
    pub fn next_step(&self) -> BridgeNextStep {
        match self.state {
            bridge_attestation_flow::State::Expired => BridgeNextStep::RequestReattestation,
            bridge_attestation_flow::State::Ready => BridgeNextStep::Receive,
            bridge_attestation_flow::State::ManualIntervention => {
                BridgeNextStep::ManualIntervention
            }
            bridge_attestation_flow::State::Awaiting
            | bridge_attestation_flow::State::Pending
            | bridge_attestation_flow::State::RateLimited => BridgeNextStep::WaitForAttestation,
        }
    }
}

uniclaviger_kernel::machine! {
    /// SelectMessage operation: Requested + Start runs the private candidate
    /// selection judgement over zero/one/multiple recorded message candidates
    /// and an explicit --message-id choice. Multiple candidates never select a
    /// default. Every other cell is an explicit reject returning `None` with
    /// no self-loop.
    pub select_message_flow {
        initial: Requested;
        states { Requested, Selecting }
        terminal { Selected, NoCandidate, SelectionRequired, WrongMessage }
        events { Start, Selected, NoCandidate, SelectionRequired, WrongMessage }
        open {}
        transitions {
            Requested { Start => Selecting }
            Selecting {
                Selected => Selected,
                NoCandidate => NoCandidate,
                SelectionRequired => SelectionRequired,
                WrongMessage => WrongMessage,
            }
        }
        reject {
            Requested { Selected, NoCandidate, SelectionRequired, WrongMessage }
            Selecting { Start }
        }
    }
}

/// Declared input for one SelectMessage call. `candidates` are the message
/// identities offered by one source observation or record; `selected` is the
/// caller's explicit `--message-id` choice when present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectMessageInput {
    pub candidates: Vec<MessageId>,
    pub selected: Option<MessageId>,
}

/// Typed answer of the single SelectMessage operation: one selected message,
/// no candidate at all, multiple candidates requiring explicit selection, or
/// an explicit selection that is not one of the offered candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectMessageOutcome {
    Selected(MessageId),
    NoCandidate,
    SelectionRequired,
    WrongMessage,
}

impl SelectMessageOutcome {
    pub fn terminal_state(&self) -> select_message_flow::State {
        match self {
            Self::Selected(_) => select_message_flow::State::Selected,
            Self::NoCandidate => select_message_flow::State::NoCandidate,
            Self::SelectionRequired => select_message_flow::State::SelectionRequired,
            Self::WrongMessage => select_message_flow::State::WrongMessage,
        }
    }
}

/// The single public SelectMessage operation handle. Zero/one/multiple
/// candidates and the explicit selection membership rule live only here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SelectMessageTask;

impl SelectMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: SelectMessageInput) -> SelectMessageOutcome {
        let state = select_message_flow::State::Requested
            .step(select_message_flow::Event::Start)
            .expect("select_message_flow accepts Start from Requested");
        let outcome = judge_select_message(input);
        let event = match outcome.terminal_state() {
            select_message_flow::State::Selected => select_message_flow::Event::Selected,
            select_message_flow::State::NoCandidate => select_message_flow::Event::NoCandidate,
            select_message_flow::State::SelectionRequired => {
                select_message_flow::Event::SelectionRequired
            }
            select_message_flow::State::WrongMessage => select_message_flow::Event::WrongMessage,
            other => panic!("unexpected SelectMessage terminal {other:?}"),
        };
        let terminal = state
            .step(event)
            .expect("select_message_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn judge_select_message(input: SelectMessageInput) -> SelectMessageOutcome {
    match (input.candidates.len(), input.selected) {
        (0, _) => SelectMessageOutcome::NoCandidate,
        (1, None) => SelectMessageOutcome::Selected(input.candidates[0]),
        (_, Some(selected)) => {
            if input.candidates.contains(&selected) {
                SelectMessageOutcome::Selected(selected)
            } else {
                SelectMessageOutcome::WrongMessage
            }
        }
        (_, None) => SelectMessageOutcome::SelectionRequired,
    }
}

uniclaviger_kernel::machine! {
    /// ResumeTransfer operation: Inspect classifies one durable record into the
    /// restored completed step set and the next legal operation class. Resume
    /// never creates a session or preview, never signs and never re-burns.
    /// Every other cell is an explicit reject returning `None` with no self-loop.
    pub resume_transfer_flow {
        initial: Inspect;
        states { Inspect }
        terminal { Restored, AwaitProof, ReceivePossible, Complete, ManualIntervention }
        events { Restored, AwaitProof, ReceivePossible, Complete, ManualIntervention }
        open {}
        transitions {
            Inspect {
                Restored => Restored,
                AwaitProof => AwaitProof,
                ReceivePossible => ReceivePossible,
                Complete => Complete,
                ManualIntervention => ManualIntervention,
            }
        }
    }
}

/// Resume action derived only from durable completed steps and recorded facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeResumeAction {
    PrecheckQuote,
    SimulateApprove,
    SimulateBurn,
    SimulateReceive,
    WaitForAttestation,
    RequestReattestationOnly,
    CheckStatus,
    Complete,
    ManualIntervention,
    Failed,
}

/// Declared input for the single ResumeTransfer operation: the durable record
/// and the command whose resume/reattest projection is requested. Resume never
/// creates a session or preview, never signs, never broadcasts and never
/// re-burns.
#[derive(Debug, Clone)]
pub struct ResumeTransferInput<'a> {
    pub command: BridgeCommand,
    pub record: &'a BridgeTransferRecord,
}

/// ResumeTransfer answer: the completed step set and the next legal operation.
/// The answer is produced only by the private ResumeTransfer judgement; Host
/// and store never re-derive completed steps or next-step state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeTransferAnswer {
    transfer_id: BridgeTransferId,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    restored_steps: Vec<BridgeWriteStep>,
    action: BridgeResumeAction,
    warnings: Vec<String>,
    manual_intervention_error: Option<BridgeError>,
    fatal_error: Option<BridgeError>,
}

impl ResumeTransferAnswer {
    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn status(&self) -> BridgeTransferStatus {
        self.status
    }

    pub fn next_step(&self) -> BridgeNextStep {
        self.next_step
    }

    pub fn restored_steps(&self) -> &[BridgeWriteStep] {
        &self.restored_steps
    }

    pub fn action(&self) -> BridgeResumeAction {
        self.action
    }

    pub fn restores(&self, step: BridgeWriteStep) -> bool {
        self.restored_steps.contains(&step)
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn manual_intervention_error(&self) -> Option<&BridgeError> {
        self.manual_intervention_error.as_ref()
    }

    pub fn fatal_error(&self) -> Option<&BridgeError> {
        self.fatal_error.as_ref()
    }
}

/// Typed answer of the single ResumeTransfer operation. Every outcome carries
/// the one answer with the completed step set and next legal operation while
/// the variant names the inspect->restored/await-proof/receive-possible/
/// complete/manual-intervention class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeTransferOutcome {
    Restored(ResumeTransferAnswer),
    AwaitProof(ResumeTransferAnswer),
    ReceivePossible(ResumeTransferAnswer),
    Complete(ResumeTransferAnswer),
    ManualIntervention(ResumeTransferAnswer),
}

impl ResumeTransferOutcome {
    pub fn terminal_state(&self) -> resume_transfer_flow::State {
        match self {
            Self::Restored(_) => resume_transfer_flow::State::Restored,
            Self::AwaitProof(_) => resume_transfer_flow::State::AwaitProof,
            Self::ReceivePossible(_) => resume_transfer_flow::State::ReceivePossible,
            Self::Complete(_) => resume_transfer_flow::State::Complete,
            Self::ManualIntervention(_) => resume_transfer_flow::State::ManualIntervention,
        }
    }

    pub fn answer(&self) -> &ResumeTransferAnswer {
        match self {
            Self::Restored(answer)
            | Self::AwaitProof(answer)
            | Self::ReceivePossible(answer)
            | Self::Complete(answer)
            | Self::ManualIntervention(answer) => answer,
        }
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        self.answer().transfer_id()
    }

    pub fn status(&self) -> BridgeTransferStatus {
        self.answer().status()
    }

    pub fn next_step(&self) -> BridgeNextStep {
        self.answer().next_step()
    }

    pub fn restored_steps(&self) -> &[BridgeWriteStep] {
        self.answer().restored_steps()
    }

    pub fn action(&self) -> BridgeResumeAction {
        self.answer().action()
    }

    pub fn restores(&self, step: BridgeWriteStep) -> bool {
        self.answer().restores(step)
    }

    pub fn warnings(&self) -> &[String] {
        self.answer().warnings()
    }

    pub fn manual_intervention_error(&self) -> Option<&BridgeError> {
        self.answer().manual_intervention_error()
    }

    pub fn fatal_error(&self) -> Option<&BridgeError> {
        self.answer().fatal_error()
    }
}

/// The single public ResumeTransfer operation handle. Completed steps and the
/// next legal operation are judged only here; from_record state re-derivation
/// is withdrawn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResumeTransferTask;

impl ResumeTransferTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ResumeTransferInput<'_>) -> ResumeTransferOutcome {
        let outcome = judge_resume_transfer(input);
        let event = match outcome.terminal_state() {
            resume_transfer_flow::State::Restored => resume_transfer_flow::Event::Restored,
            resume_transfer_flow::State::AwaitProof => resume_transfer_flow::Event::AwaitProof,
            resume_transfer_flow::State::ReceivePossible => {
                resume_transfer_flow::Event::ReceivePossible
            }
            resume_transfer_flow::State::Complete => resume_transfer_flow::Event::Complete,
            resume_transfer_flow::State::ManualIntervention => {
                resume_transfer_flow::Event::ManualIntervention
            }
            other => panic!("unexpected ResumeTransfer terminal {other:?}"),
        };
        let terminal = resume_transfer_flow::State::Inspect
            .step(event)
            .expect("resume_transfer_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn resume_terminal(action: BridgeResumeAction, fatal: bool) -> resume_transfer_flow::State {
    if fatal {
        return resume_transfer_flow::State::ManualIntervention;
    }
    match action {
        BridgeResumeAction::PrecheckQuote
        | BridgeResumeAction::SimulateApprove
        | BridgeResumeAction::SimulateBurn
        | BridgeResumeAction::CheckStatus => resume_transfer_flow::State::Restored,
        BridgeResumeAction::WaitForAttestation
        | BridgeResumeAction::RequestReattestationOnly => {
            resume_transfer_flow::State::AwaitProof
        }
        BridgeResumeAction::SimulateReceive => {
            resume_transfer_flow::State::ReceivePossible
        }
        BridgeResumeAction::Complete => resume_transfer_flow::State::Complete,
        BridgeResumeAction::ManualIntervention | BridgeResumeAction::Failed => {
            resume_transfer_flow::State::ManualIntervention
        }
    }
}

fn judge_resume_transfer(input: ResumeTransferInput<'_>) -> ResumeTransferOutcome {
    let record = input.record;
    let mut restored_steps = Vec::new();
    for (step, step_record) in [
        (BridgeWriteStep::Approve, record.approve()),
        (BridgeWriteStep::Burn, record.burn()),
        (BridgeWriteStep::Receive, record.receive()),
    ] {
        if matches!(
            step_record.state(),
            BridgeStepState::Confirmed | BridgeStepState::Skipped
        ) {
            restored_steps.push(step);
        }
    }
    let status = record.status();
    let has_message_facts = record.message_id().is_some() && record.verified().is_some();
    let (action, next_step) = match status {
        BridgeTransferStatus::Precheck | BridgeTransferStatus::Quoted => {
            (BridgeResumeAction::PrecheckQuote, BridgeNextStep::Precheck)
        }
        BridgeTransferStatus::ApproveNeeded | BridgeTransferStatus::ApproveSimulated => {
            (BridgeResumeAction::SimulateApprove, BridgeNextStep::Approve)
        }
        BridgeTransferStatus::ApproveSkipped | BridgeTransferStatus::ApproveConfirmed => {
            (BridgeResumeAction::SimulateBurn, BridgeNextStep::Burn)
        }
        BridgeTransferStatus::BurnSimulated | BridgeTransferStatus::BurnFailed => {
            // The burn was never confirmed; only an explicit new
            // simulation and confirmation may follow a definite failure.
            (BridgeResumeAction::SimulateBurn, BridgeNextStep::Burn)
        }
        BridgeTransferStatus::BurnConfirmed => {
            if has_message_facts {
                (
                    BridgeResumeAction::WaitForAttestation,
                    BridgeNextStep::WaitForAttestation,
                )
            } else {
                (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
            }
        }
        BridgeTransferStatus::BurnUnknown | BridgeTransferStatus::SubmitUnknown => {
            // Unknown broadcast retains the local signature and must be
            // queried; automatic re-burn is forbidden.
            (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
        }
        BridgeTransferStatus::AttestationPending => (
            BridgeResumeAction::WaitForAttestation,
            BridgeNextStep::WaitForAttestation,
        ),
        BridgeTransferStatus::AttestationExpired => (
            BridgeResumeAction::RequestReattestationOnly,
            BridgeNextStep::RequestReattestation,
        ),
        BridgeTransferStatus::AttestationReady => {
            (BridgeResumeAction::SimulateReceive, BridgeNextStep::Receive)
        }
        BridgeTransferStatus::ReceiveSimulated | BridgeTransferStatus::ReceiveFailed => {
            (BridgeResumeAction::SimulateReceive, BridgeNextStep::Receive)
        }
        BridgeTransferStatus::ReceiveUnknown => {
            (BridgeResumeAction::CheckStatus, BridgeNextStep::CheckStatus)
        }
        BridgeTransferStatus::ReceiveConfirmed | BridgeTransferStatus::Completed => {
            (BridgeResumeAction::Complete, BridgeNextStep::Complete)
        }
        BridgeTransferStatus::ManualIntervention => (
            BridgeResumeAction::ManualIntervention,
            BridgeNextStep::ManualIntervention,
        ),
        BridgeTransferStatus::Failed | BridgeTransferStatus::Rejected => {
            (BridgeResumeAction::Failed, BridgeNextStep::FixInput)
        }
    };
    // A confirmed or unknown burn is never turned into a new burn action,
    // regardless of status/step disagreement in stored facts.
    let burn_touched = matches!(
        record.burn().state(),
        BridgeStepState::Confirmed | BridgeStepState::SubmitUnknown
    );
    let fatal_error = if burn_touched && action == BridgeResumeAction::SimulateBurn {
        Some(bridge_error(
            BridgeErrorCode::SubmitUnknown,
            BridgeStage::Resume,
            false,
            "query the existing burn status; never automatically re-burn",
        ))
    } else {
        None
    };
    let mut warnings = Vec::new();
    if !restored_steps.is_empty() {
        let restored: Vec<&str> = restored_steps.iter().map(|step| step.as_str()).collect();
        warnings.push(format!("restored completed steps: {}", restored.join(",")));
    }
    if action == BridgeResumeAction::RequestReattestationOnly
        && input.command == BridgeCommand::Reattest
    {
        warnings.push(
            "reattest only requests a fresh Iris attestation; it never authorizes a chain operation"
                .to_string(),
        );
    }
    let manual_intervention_error = if action == BridgeResumeAction::ManualIntervention {
        Some(bridge_error(
            BridgeErrorCode::ManualIntervention,
            BridgeStage::Resume,
            false,
            "follow the manual intervention guidance; no automatic refund exists",
        ))
    } else {
        None
    };
    let answer = ResumeTransferAnswer {
        transfer_id: record.transfer_id().clone(),
        status,
        next_step,
        restored_steps,
        action,
        warnings,
        manual_intervention_error,
        fatal_error,
    };
    match resume_terminal(action, answer.fatal_error().is_some()) {
        resume_transfer_flow::State::Restored => ResumeTransferOutcome::Restored(answer),
        resume_transfer_flow::State::AwaitProof => ResumeTransferOutcome::AwaitProof(answer),
        resume_transfer_flow::State::ReceivePossible => {
            ResumeTransferOutcome::ReceivePossible(answer)
        }
        resume_transfer_flow::State::Complete => ResumeTransferOutcome::Complete(answer),
        resume_transfer_flow::State::ManualIntervention => {
            ResumeTransferOutcome::ManualIntervention(answer)
        }
        other => panic!("unexpected ResumeTransfer terminal {other:?}"),
    }
}
