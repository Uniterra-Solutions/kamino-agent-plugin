//! Canonical bridge step-digest operation, preview construction and record
//! binding.
//!
//! Every write step gets its own independently bound 32-byte digest over a
//! deterministic, self-describing canonical payload. The payload binds the
//! approved route, step chain, payer account, recipient, amount, mode, fee
//! bound, message identity, signer slot and signature scheme plus the nonce and
//! fixed 300-second validity window. The single public `step_digest_flow` /
//! `StepDigestTask` operation owns step content binding, the
//! `uniclaviger-bridge-confirmation/v1` canonical encoding, preview
//! construction/verification and the preview time window. The raw encoder
//! stays private to this crate:
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::canonical_payload;
//! ```

use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{RequestId, Revision, Timestamp};
use uniclaviger_data::signer::{SignatureScheme, SignerChain, SignerKeySlot};

use crate::policy::{bridge_error, contract_violation};

uniclaviger_kernel::machine! {
    /// Step digest operation: content binding, canonical payload/digest
    /// derivation, preview verification, fixed preview-window validation and
    /// preview record construction. Every other cell is an explicit reject
    /// returning `None` with no self-loop.
    pub step_digest_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal {
            Bound, Preview, Verified, Recorded, ClockRegressed, Expired, Refused,
        }
        events {
            Begin, Bound, Preview, Verified, Recorded, ClockRegressed, Expired,
            Refused,
        }
        open {}
        transitions {
            Requested {
                Begin => Classifying,
            }
            Classifying {
                Bound => Bound,
                Preview => Preview,
                Verified => Verified,
                Recorded => Recorded,
                ClockRegressed => ClockRegressed,
                Expired => Expired,
                Refused => Refused,
            }
        }
        reject {
            Requested {
                Bound, Preview, Verified, Recorded, ClockRegressed, Expired,
                Refused,
            }
            Classifying { Begin }
        }
    }
}

/// Declared input for the single step digest operation. One operation answers
/// step content binding, message binding, canonical payload/preview
/// derivation, preview verification, preview time-window validity, preview
/// record construction and a missing/unreadable preview refusal.
#[derive(Debug, Clone)]
pub enum StepDigestInput<'a> {
    BindFields {
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        step: BridgeWriteStep,
        route: BridgeRoute,
        payer: ChainAccountAddress,
        account: ChainAccountAddress,
        recipient: BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        message_id: Option<MessageId>,
        signer_slot: SignerKeySlot,
        signer_scheme: SignatureScheme,
    },
    BindRecord {
        record: &'a BridgeTransferRecord,
        step: BridgeWriteStep,
        step_account: &'a ChainAccountAddress,
        message_id: Option<MessageId>,
    },
    CheckMessageBinding {
        step: BridgeWriteStep,
        message_id: Option<MessageId>,
        recorded_message_id: Option<MessageId>,
        effective_message_id: Option<MessageId>,
    },
    BuildPreview {
        binding: BridgeStepBinding,
        nonce: String,
        issued_at: Timestamp,
        expires_at: Option<Timestamp>,
    },
    VerifyPreview {
        record: &'a BridgePreviewRecord,
        expected: &'a BridgeStepBinding,
    },
    VerifyStoredPreview {
        record: &'a BridgePreviewRecord,
        expected: &'a BridgeStepBinding,
        expected_digest: BridgeDigest,
        expected_payload: &'a [u8],
    },
    ValidatePreviewWindow {
        issued_at: Timestamp,
        expires_at: Timestamp,
        now: Timestamp,
        last_observed: Option<Timestamp>,
    },
    ClassifyPreviewWindow {
        issued_at: Timestamp,
        now: Timestamp,
        last_observed: Option<Timestamp>,
    },
    RecordPreview {
        preview: &'a BridgeStepPreview,
        revision: Revision,
        state: BridgePreviewState,
    },
    PreviewLoadUnavailable,
}

/// Typed answer of the single step digest operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepDigestOutcome {
    Bound(BridgeStepBinding),
    Preview(BridgeStepPreview),
    Verified,
    Recorded(BridgePreviewRecord),
    ClockRegressed,
    Expired,
    Refused(BridgeError),
}

impl StepDigestOutcome {
    pub fn terminal_state(&self) -> step_digest_flow::State {
        match self {
            Self::Bound(_) => step_digest_flow::State::Bound,
            Self::Preview(_) => step_digest_flow::State::Preview,
            Self::Verified => step_digest_flow::State::Verified,
            Self::Recorded(_) => step_digest_flow::State::Recorded,
            Self::ClockRegressed => step_digest_flow::State::ClockRegressed,
            Self::Expired => step_digest_flow::State::Expired,
            Self::Refused(_) => step_digest_flow::State::Refused,
        }
    }

    pub fn into_binding(self) -> Result<BridgeStepBinding, BridgeError> {
        match self {
            Self::Bound(binding) => Ok(binding),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for(other.terminal_state())),
        }
    }

    pub fn into_preview(self) -> Result<BridgeStepPreview, BridgeError> {
        match self {
            Self::Preview(preview) => Ok(preview),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for(other.terminal_state())),
        }
    }

    pub fn into_verified(self) -> Result<(), BridgeError> {
        match self {
            Self::Verified => Ok(()),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for(other.terminal_state())),
        }
    }

    pub fn into_record(self) -> Result<BridgePreviewRecord, BridgeError> {
        match self {
            Self::Recorded(record) => Ok(record),
            Self::Refused(error) => Err(error),
            other => Err(contract_violation_for(other.terminal_state())),
        }
    }
}

fn contract_violation_for(_state: step_digest_flow::State) -> BridgeError {
    contract_violation()
}

/// The single public step digest operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StepDigestTask;

impl StepDigestTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: StepDigestInput<'_>) -> StepDigestOutcome {
        let state = step_digest_flow::State::Requested
            .step(step_digest_flow::Event::Begin)
            .expect("step_digest_flow accepts Begin from Requested");
        let (outcome, event) = match judge_step_digest(input) {
            Ok(JudgedStepDigest::Bound(binding)) => {
                (StepDigestOutcome::Bound(binding), step_digest_flow::Event::Bound)
            }
            Ok(JudgedStepDigest::Preview(preview)) => (
                StepDigestOutcome::Preview(preview),
                step_digest_flow::Event::Preview,
            ),
            Ok(JudgedStepDigest::Verified) => (
                StepDigestOutcome::Verified,
                step_digest_flow::Event::Verified,
            ),
            Ok(JudgedStepDigest::Recorded(record)) => (
                StepDigestOutcome::Recorded(record),
                step_digest_flow::Event::Recorded,
            ),
            Ok(JudgedStepDigest::ClockRegressed) => (
                StepDigestOutcome::ClockRegressed,
                step_digest_flow::Event::ClockRegressed,
            ),
            Ok(JudgedStepDigest::Expired) => (
                StepDigestOutcome::Expired,
                step_digest_flow::Event::Expired,
            ),
            Err(error) => (
                StepDigestOutcome::Refused(error),
                step_digest_flow::Event::Refused,
            ),
        };
        let terminal = state
            .step(event)
            .expect("step_digest_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

enum JudgedStepDigest {
    Bound(BridgeStepBinding),
    Preview(BridgeStepPreview),
    Verified,
    Recorded(BridgePreviewRecord),
    ClockRegressed,
    Expired,
}

fn judge_step_digest(input: StepDigestInput<'_>) -> Result<JudgedStepDigest, BridgeError> {
    match input {
        StepDigestInput::BindFields {
            transfer_id,
            source_request_id,
            step,
            route,
            payer,
            account,
            recipient,
            amount,
            mode,
            fee_bound,
            message_id,
            signer_slot,
            signer_scheme,
        } => BridgeStepBinding::validated(
            transfer_id,
            source_request_id,
            step,
            route,
            payer,
            account,
            recipient,
            amount,
            mode,
            fee_bound,
            message_id,
            signer_slot,
            signer_scheme,
        )
        .map(JudgedStepDigest::Bound),
        StepDigestInput::BindRecord {
            record,
            step,
            step_account,
            message_id,
        } => {
            let chain = step_chain(record.route(), step);
            let (signer_slot, signer_scheme) = slot_and_scheme(chain);
            BridgeStepBinding::validated(
                record.transfer_id().clone(),
                record.source_request_id().clone(),
                step,
                record.route(),
                record.payer().clone(),
                step_account.clone(),
                record.recipient().clone(),
                record.amount(),
                record.mode(),
                record.fee_bound(),
                message_id,
                signer_slot,
                signer_scheme,
            )
            .map(JudgedStepDigest::Bound)
        }
        StepDigestInput::CheckMessageBinding {
            step,
            message_id,
            recorded_message_id,
            effective_message_id,
        } => {
            judge_message_binding(
                step,
                message_id,
                MessageContext::Record {
                    recorded_message_id,
                    effective_message_id,
                },
            )?;
            Ok(JudgedStepDigest::Verified)
        }
        StepDigestInput::BuildPreview {
            binding,
            nonce,
            issued_at,
            expires_at,
        } => judge_build_preview(binding, &nonce, issued_at, expires_at)
            .map(JudgedStepDigest::Preview),
        StepDigestInput::VerifyPreview { record, expected } => {
            judge_verify_preview(record, expected)?;
            Ok(JudgedStepDigest::Verified)
        }
        StepDigestInput::VerifyStoredPreview {
            record,
            expected,
            expected_digest,
            expected_payload,
        } => {
            judge_verify_stored_preview(record, expected, expected_digest, expected_payload)?;
            Ok(JudgedStepDigest::Verified)
        }
        StepDigestInput::ValidatePreviewWindow {
            issued_at,
            expires_at,
            now,
            last_observed,
        } => {
            judge_preview_time(issued_at, expires_at, now, last_observed)?;
            Ok(JudgedStepDigest::Verified)
        }
        StepDigestInput::ClassifyPreviewWindow {
            issued_at,
            now,
            last_observed,
        } => {
            if clock_regressed(issued_at, now, last_observed) {
                Ok(JudgedStepDigest::ClockRegressed)
            } else {
                Ok(JudgedStepDigest::Expired)
            }
        }
        StepDigestInput::RecordPreview {
            preview,
            revision,
            state,
        } => judge_record_preview(preview, revision, state).map(JudgedStepDigest::Recorded),
        StepDigestInput::PreviewLoadUnavailable => Err(bridge_error(
            BridgeErrorCode::ConfirmationDigestMismatch,
            BridgeStage::Confirm,
            false,
            "preview payload does not match its confirmation digest; re-simulate",
        )),
    }
}

fn write_value(buffer: &mut Vec<u8>, name: &str, value: &[u8]) {
    buffer.extend_from_slice(&(name.len() as u32).to_be_bytes());
    buffer.extend_from_slice(name.as_bytes());
    buffer.extend_from_slice(&(value.len() as u64).to_be_bytes());
    buffer.extend_from_slice(value);
}

fn i64_bytes(value: i64) -> [u8; 8] {
    value.to_be_bytes()
}

fn bool_bytes(value: bool) -> [u8; 1] {
    [u8::from(value)]
}

fn option_bytes(inner: Option<Vec<u8>>) -> Vec<u8> {
    match inner {
        None => vec![0],
        Some(mut bytes) => {
            let mut out = Vec::with_capacity(bytes.len() + 1);
            out.push(1);
            out.append(&mut bytes);
            out
        }
    }
}

pub(crate) fn step_chain(route: BridgeRoute, step: BridgeWriteStep) -> BridgeChain {
    match step {
        BridgeWriteStep::Approve | BridgeWriteStep::Burn => route.source(),
        BridgeWriteStep::Receive => route.destination(),
    }
}

fn signer_chain(chain: BridgeChain) -> SignerChain {
    match chain {
        BridgeChain::EthereumMainnet => SignerChain::EthereumMainnet,
        BridgeChain::ArbitrumOne => SignerChain::ArbitrumOne,
        BridgeChain::SolanaMainnetBeta => SignerChain::SolanaMainnetBeta,
    }
}

pub(crate) fn slot_and_scheme(chain: BridgeChain) -> (SignerKeySlot, SignatureScheme) {
    let slot = if chain.evm_chain_id().is_some() {
        SignerKeySlot::EvmEcdsa
    } else {
        SignerKeySlot::SolanaEd25519
    };
    (slot, slot.scheme())
}

fn address_text(address: &ChainAddress) -> &str {
    match address {
        ChainAddress::Evm(value) => value.as_str(),
        ChainAddress::Solana(value) => value.as_str(),
    }
}

/// Frozen input fields bound into one write-step digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeStepBinding {
    transfer_id: BridgeTransferId,
    source_request_id: RequestId,
    step: BridgeWriteStep,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    account: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    message_id: Option<MessageId>,
    signer_slot: SignerKeySlot,
    signer_scheme: SignatureScheme,
}

impl BridgeStepBinding {
    #[allow(clippy::too_many_arguments)]
    fn validated(
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        step: BridgeWriteStep,
        route: BridgeRoute,
        payer: ChainAccountAddress,
        account: ChainAccountAddress,
        recipient: BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        message_id: Option<MessageId>,
        signer_slot: SignerKeySlot,
        signer_scheme: SignatureScheme,
    ) -> Result<Self, BridgeError> {
        if source_request_id.0.is_empty() {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Preview,
                false,
                "supply a non-empty source request identity before previewing a step",
            ));
        }
        if payer.chain() != route.source() {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Preview,
                false,
                "use a payer account on the route source chain",
            ));
        }
        if recipient.chain() != route.destination() {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Preview,
                false,
                "use a recipient account on the route destination chain",
            ));
        }
        let chain = step_chain(route, step);
        if account.chain() != chain {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Preview,
                false,
                "use a step payer account on the step chain",
            ));
        }
        if matches!(step, BridgeWriteStep::Approve | BridgeWriteStep::Burn) && account != payer {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Preview,
                false,
                "source-chain approve and burn steps must use the transfer payer account",
            ));
        }
        judge_message_binding(step, message_id, MessageContext::PresenceOnly)?;
        if crate::policy::CheckProtocolAmountTask::new()
            .check(crate::policy::CheckProtocolAmountInput::Terms {
                amount,
                fee_bound,
            })
            .error_code
            .is_some()
        {
            return Err(bridge_error(
                BridgeErrorCode::InvalidFeeBound,
                BridgeStage::Preview,
                false,
                "provide a fee bound lower than the transfer amount",
            ));
        }
        let (expected_slot, expected_scheme) = slot_and_scheme(chain);
        if signer_slot != expected_slot
            || signer_scheme != expected_scheme
            || signer_scheme != signer_slot.scheme()
        {
            return Err(bridge_error(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Preview,
                false,
                "bind the step digest to the signer slot and scheme required by the step chain",
            ));
        }
        Ok(Self {
            transfer_id,
            source_request_id,
            step,
            route,
            payer,
            account,
            recipient,
            amount,
            mode,
            fee_bound,
            message_id,
            signer_slot,
            signer_scheme,
        })
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn source_request_id(&self) -> &RequestId {
        &self.source_request_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn route(&self) -> BridgeRoute {
        self.route
    }

    pub fn step_chain(&self) -> BridgeChain {
        step_chain(self.route, self.step)
    }

    pub fn payer(&self) -> &ChainAccountAddress {
        &self.payer
    }

    pub fn account(&self) -> &ChainAccountAddress {
        &self.account
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn mode(&self) -> BridgeMode {
        self.mode
    }

    pub fn fee_bound(&self) -> UsdcFee {
        self.fee_bound
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message_id
    }

    pub fn signer_slot(&self) -> SignerKeySlot {
        self.signer_slot
    }

    pub fn signer_scheme(&self) -> SignatureScheme {
        self.signer_scheme
    }

    pub fn signer_chain(&self) -> SignerChain {
        signer_chain(self.step_chain())
    }
}

enum MessageContext {
    PresenceOnly,
    Record {
        recorded_message_id: Option<MessageId>,
        effective_message_id: Option<MessageId>,
    },
}

fn judge_message_binding(
    step: BridgeWriteStep,
    message_id: Option<MessageId>,
    context: MessageContext,
) -> Result<(), BridgeError> {
    match step {
        BridgeWriteStep::Approve => {
            if message_id.is_some() {
                return Err(bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Preview,
                    false,
                    "approval previews must not bind a message identity",
                ));
            }
        }
        BridgeWriteStep::Burn => {
            if message_id.is_none() {
                return Err(match context {
                    MessageContext::PresenceOnly => bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Preview,
                        false,
                        "burn and receive previews require a message identity",
                    ),
                    MessageContext::Record { .. } => bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Preview,
                        false,
                        "burn previews require the simulated message identity",
                    ),
                });
            }
            if let MessageContext::Record {
                recorded_message_id: Some(record_message),
                ..
            } = context
                && message_id != Some(record_message)
            {
                return Err(bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Confirm,
                    false,
                    "burn message identity differs from the recorded transfer message",
                ));
            }
        }
        BridgeWriteStep::Receive => match context {
            MessageContext::PresenceOnly => {
                if message_id.is_none() {
                    return Err(bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Preview,
                        false,
                        "burn and receive previews require a message identity",
                    ));
                }
            }
            MessageContext::Record {
                effective_message_id,
                ..
            } => {
                let recorded = effective_message_id.ok_or_else(|| {
                    bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Receive,
                        false,
                        "receive requires the effective recorded message identity",
                    )
                })?;
                if message_id != Some(recorded) {
                    return Err(bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Receive,
                        false,
                        "receive message identity must match the effective recorded message",
                    ));
                }
            }
        },
    }
    Ok(())
}

fn recipient_fields(recipient: &BridgeRecipient) -> (&'static str, &'static str) {
    match recipient.address() {
        BridgeRecipientAddress::Evm(_) => ("evm", ""),
        BridgeRecipientAddress::Solana(_) => ("token_account", ""),
    }
}

fn canonical_payload(
    binding: &BridgeStepBinding,
    nonce: &str,
    issued_at: Timestamp,
    expires_at: Timestamp,
) -> Result<Vec<u8>, BridgeError> {
    let mut out = Vec::new();
    write_value(&mut out, "domain", BRIDGE_CONFIRMATION_DOMAIN.as_bytes());
    write_value(
        &mut out,
        "schema_version",
        BRIDGE_PREVIEW_SCHEMA_VERSION.as_bytes(),
    );
    write_value(&mut out, "step", binding.step.as_str().as_bytes());
    write_value(
        &mut out,
        "transfer_id",
        binding.transfer_id.as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "source_request_id",
        binding.source_request_id.0.as_bytes(),
    );
    write_value(
        &mut out,
        "route_source",
        binding.route.source().as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "route_destination",
        binding.route.destination().as_str().as_bytes(),
    );
    let chain = binding.step_chain();
    write_value(&mut out, "step_chain", chain.as_str().as_bytes());
    write_value(
        &mut out,
        "signer_chain",
        binding.signer_chain().as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "signer_slot",
        binding.signer_slot.as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "signer_scheme",
        binding.signer_scheme.as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "payer_chain",
        binding.payer.chain().as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "payer_address",
        address_text(binding.payer.address()).as_bytes(),
    );
    write_value(
        &mut out,
        "account_chain",
        binding.account.chain().as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "account_address",
        address_text(binding.account.address()).as_bytes(),
    );
    write_value(
        &mut out,
        "recipient_chain",
        binding.recipient.chain().as_str().as_bytes(),
    );
    let (kind, _) = recipient_fields(&binding.recipient);
    write_value(&mut out, "recipient_kind", kind.as_bytes());
    match binding.recipient.address() {
        BridgeRecipientAddress::Evm(address) => {
            write_value(&mut out, "recipient_evm", address.as_str().as_bytes());
            for name in [
                "recipient_owner",
                "recipient_usdc_mint",
                "recipient_ata",
                "recipient_ata_mint",
                "recipient_ata_owner",
            ] {
                write_value(&mut out, name, b"");
            }
        }
        BridgeRecipientAddress::Solana(recipient) => {
            write_value(&mut out, "recipient_evm", b"");
            write_value(
                &mut out,
                "recipient_owner",
                recipient.owner().as_str().as_bytes(),
            );
            write_value(
                &mut out,
                "recipient_usdc_mint",
                recipient.usdc_mint().0.as_bytes(),
            );
            write_value(
                &mut out,
                "recipient_ata",
                recipient.ata().as_str().as_bytes(),
            );
            write_value(
                &mut out,
                "recipient_ata_mint",
                recipient.ata_mint().0.as_bytes(),
            );
            write_value(
                &mut out,
                "recipient_ata_owner",
                recipient.ata_owner().as_str().as_bytes(),
            );
        }
    }
    write_value(
        &mut out,
        "amount_base_units",
        &binding.amount.base_units().to_be_bytes(),
    );
    write_value(&mut out, "mode", binding.mode.as_str().as_bytes());
    write_value(
        &mut out,
        "fee_bound_base_units",
        &binding.fee_bound.base_units().to_be_bytes(),
    );
    write_value(
        &mut out,
        "message_id_present",
        &bool_bytes(binding.message_id.is_some()),
    );
    write_value(
        &mut out,
        "message_id",
        &option_bytes(binding.message_id.map(|id| id.bytes().to_vec())),
    );
    write_value(&mut out, "nonce", nonce.as_bytes());
    write_value(
        &mut out,
        "issued_at_millis",
        &i64_bytes(issued_at.as_millis()),
    );
    write_value(
        &mut out,
        "expires_at_millis",
        &i64_bytes(expires_at.as_millis()),
    );
    Ok(out)
}

fn digest_from_payload(payload: &[u8]) -> BridgeDigest {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    BridgeDigest::from_bytes(hasher.finalize().into())
}

fn nonce_is_valid(nonce: &str) -> bool {
    !nonce.is_empty()
        && nonce.len() <= 128
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Canonical bridge step preview: exact payload bytes, confirmation digest and
/// fixed 300-second issued/expiry window for one bound write step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeStepPreview {
    binding: BridgeStepBinding,
    canonical_payload: Vec<u8>,
    digest: BridgeDigest,
    nonce: String,
    issued_at: Timestamp,
    expires_at: Timestamp,
}

impl BridgeStepPreview {
    pub fn binding(&self) -> &BridgeStepBinding {
        &self.binding
    }

    pub fn canonical_payload(&self) -> &[u8] {
        &self.canonical_payload
    }

    pub fn digest(&self) -> BridgeDigest {
        self.digest
    }

    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    pub fn expires_at(&self) -> Timestamp {
        self.expires_at
    }
}

fn judge_build_preview(
    binding: BridgeStepBinding,
    nonce: &str,
    issued_at: Timestamp,
    expires_at: Option<Timestamp>,
) -> Result<BridgeStepPreview, BridgeError> {
    if issued_at.as_millis() < 0 {
        return Err(bridge_error(
            BridgeErrorCode::PreviewUnavailable,
            BridgeStage::Preview,
            false,
            "use a non-negative preview issue timestamp",
        ));
    }
    let expected_expiry = issued_at
        .as_millis()
        .checked_add(BRIDGE_PREVIEW_TTL_MILLIS)
        .ok_or_else(contract_violation)?;
    let expires_at = match expires_at {
        Some(value) => {
            if value.as_millis() != expected_expiry {
                return Err(bridge_error(
                    BridgeErrorCode::ConfirmationExpired,
                    BridgeStage::Preview,
                    false,
                    "preview expiry must equal issue time plus exactly 300000 ms",
                ));
            }
            value
        }
        None => Timestamp::from_millis(expected_expiry),
    };
    if !nonce_is_valid(nonce) {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Preview,
            false,
            "use an ASCII alphanumeric preview nonce up to 128 characters",
        ));
    }
    let payload = canonical_payload(&binding, nonce, issued_at, expires_at)?;
    if payload.is_empty() || payload.len() > MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES {
        return Err(bridge_error(
            BridgeErrorCode::PreviewUnavailable,
            BridgeStage::Preview,
            false,
            "preview payload size is out of range; restart preview construction",
        ));
    }
    let digest = digest_from_payload(&payload);
    BridgePreviewRecord::new(
        digest,
        binding.transfer_id.clone(),
        binding.source_request_id.clone(),
        binding.step,
        binding.route,
        binding.amount,
        binding.mode,
        binding.fee_bound,
        binding.recipient.clone(),
        binding.message_id,
        payload.clone(),
        nonce,
        issued_at,
        expires_at,
        Revision::INITIAL,
        BridgePreviewState::Available,
    )
    .map_err(|_| contract_violation())?;
    Ok(BridgeStepPreview {
        binding,
        canonical_payload: payload,
        digest,
        nonce: nonce.to_string(),
        issued_at,
        expires_at,
    })
}

fn judge_record_preview(
    preview: &BridgeStepPreview,
    revision: Revision,
    state: BridgePreviewState,
) -> Result<BridgePreviewRecord, BridgeError> {
    BridgePreviewRecord::new(
        preview.digest,
        preview.binding.transfer_id.clone(),
        preview.binding.source_request_id.clone(),
        preview.binding.step,
        preview.binding.route,
        preview.binding.amount,
        preview.binding.mode,
        preview.binding.fee_bound,
        preview.binding.recipient.clone(),
        preview.binding.message_id,
        preview.canonical_payload.clone(),
        preview.nonce.clone(),
        preview.issued_at,
        preview.expires_at,
        revision,
        state,
    )
    .map_err(|_| contract_violation())
}

fn verify_record_payload(record: &BridgePreviewRecord) -> Result<(), BridgeError> {
    if record.canonical_payload().is_empty()
        || record.canonical_payload().len() > MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES
    {
        return Err(bridge_error(
            BridgeErrorCode::PreviewUnavailable,
            BridgeStage::Confirm,
            false,
            "discard the malformed preview record and re-simulate",
        ));
    }
    if digest_from_payload(record.canonical_payload()) != record.digest() {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationDigestMismatch,
            BridgeStage::Confirm,
            false,
            "preview payload does not match its confirmation digest; re-simulate",
        ));
    }
    let expected = record
        .issued_at()
        .as_millis()
        .checked_add(BRIDGE_PREVIEW_TTL_MILLIS);
    if expected != Some(record.expires_at().as_millis()) {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "preview validity is not exactly 300000 ms; re-simulate",
        ));
    }
    Ok(())
}

fn stored_preview_mismatch() -> BridgeError {
    bridge_error(
        BridgeErrorCode::PreviewUnavailable,
        BridgeStage::Store,
        false,
        "stored preview does not match the simulated step; re-simulate",
    )
}

fn binding_matches_record(record: &BridgePreviewRecord, expected: &BridgeStepBinding) -> bool {
    record.transfer_id() == expected.transfer_id()
        && record.source_request_id() == expected.source_request_id()
        && record.step() == expected.step()
        && record.route() == expected.route()
        && record.amount() == expected.amount()
        && record.mode() == expected.mode()
        && record.fee_bound() == expected.fee_bound()
        && record.recipient() == expected.recipient()
        && record.message_id() == expected.message_id()
}

fn judge_verify_preview(
    record: &BridgePreviewRecord,
    expected: &BridgeStepBinding,
) -> Result<(), BridgeError> {
    verify_record_payload(record)?;
    let recomputed =
        canonical_payload(expected, record.nonce(), record.issued_at(), record.expires_at());
    let payload_matches = match recomputed {
        Ok(payload) => payload == record.canonical_payload(),
        Err(_) => false,
    };
    if !payload_matches || !binding_matches_record(record, expected) {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationDigestMismatch,
            BridgeStage::Confirm,
            false,
            "a bound field changed after preview; the old confirmation is invalid, re-simulate",
        ));
    }
    Ok(())
}

fn judge_verify_stored_preview(
    record: &BridgePreviewRecord,
    expected: &BridgeStepBinding,
    expected_digest: BridgeDigest,
    expected_payload: &[u8],
) -> Result<(), BridgeError> {
    if record.digest() != expected_digest
        || record.canonical_payload() != expected_payload
        || !binding_matches_record(record, expected)
    {
        return Err(stored_preview_mismatch());
    }
    verify_record_payload(record)
}

fn clock_regressed(
    issued_at: Timestamp,
    now: Timestamp,
    last_observed: Option<Timestamp>,
) -> bool {
    last_observed.is_some_and(|last| now.as_millis() < last.as_millis())
        || now.as_millis() < issued_at.as_millis()
}

fn judge_preview_time(
    issued_at: Timestamp,
    expires_at: Timestamp,
    now: Timestamp,
    last_observed: Option<Timestamp>,
) -> Result<(), BridgeError> {
    if issued_at.as_millis() < 0 {
        return Err(bridge_error(
            BridgeErrorCode::PreviewUnavailable,
            BridgeStage::Preview,
            false,
            "re-simulate with a positive issue timestamp",
        ));
    }
    let expected = issued_at
        .as_millis()
        .checked_add(BRIDGE_PREVIEW_TTL_MILLIS)
        .ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::ConfirmationExpired,
                BridgeStage::Confirm,
                false,
                "re-simulate because the preview expiry overflows",
            )
        })?;
    if expires_at.as_millis() != expected {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "re-simulate because preview validity must be exactly 300000 ms",
        ));
    }
    if let Some(last) = last_observed {
        if now.as_millis() < last.as_millis() {
            return Err(bridge_error(
                BridgeErrorCode::ConfirmationExpired,
                BridgeStage::Confirm,
                false,
                "clock moved backwards; reject the confirmation and re-simulate",
            ));
        }
    }
    if now.as_millis() < issued_at.as_millis() {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "clock is earlier than the preview issue time; re-simulate",
        ));
    }
    if now.as_millis() >= expires_at.as_millis() {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "the 300000 ms preview window expired; re-simulate and reconfirm",
        ));
    }
    Ok(())
}
