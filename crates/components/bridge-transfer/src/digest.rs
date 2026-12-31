//! Canonical bridge step-digest payload, preview construction and record
//! binding.
//!
//! Every write step gets its own independently bound 32-byte digest over a
//! deterministic, self-describing canonical payload. The payload binds the
//! approved route, step chain, payer account, recipient, amount, mode, fee
//! bound, message identity, signer slot and signature scheme plus the nonce and
//! fixed 300-second validity window. The raw encoder stays private to this
//! crate:
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::digest::canonical_payload;
//! ```

use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{RequestId, Revision, Timestamp};
use uniclaviger_data::signer::{SignatureScheme, SignerChain, SignerKeySlot};

use crate::policy::{bridge_error, contract_violation};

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

fn step_chain(route: BridgeRoute, step: BridgeWriteStep) -> BridgeChain {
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

fn expected_slot_and_scheme(chain: BridgeChain) -> (SignerKeySlot, SignatureScheme) {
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
    pub fn new(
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
            BridgeWriteStep::Burn | BridgeWriteStep::Receive => {
                if message_id.is_none() {
                    return Err(bridge_error(
                        BridgeErrorCode::MessageMismatch,
                        BridgeStage::Preview,
                        false,
                        "burn and receive previews require a message identity",
                    ));
                }
            }
        }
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
        let (expected_slot, expected_scheme) = expected_slot_and_scheme(chain);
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

fn recipient_fields(recipient: &BridgeRecipient) -> (&'static str, &'static str) {
    match recipient.address() {
        BridgeRecipientAddress::Evm(_) => ("evm", ""),
        BridgeRecipientAddress::Solana(_) => ("token_account", ""),
    }
}

pub(crate) fn canonical_payload(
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

pub(crate) fn digest_from_payload(payload: &[u8]) -> BridgeDigest {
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
    /// Build the canonical payload and digest from a bound step, nonce and
    /// fixed 300000 ms window. The expiry must equal `issued_at + 300000`.
    pub fn build(
        binding: BridgeStepBinding,
        nonce: &str,
        issued_at: Timestamp,
        expires_at: Timestamp,
    ) -> Result<Self, BridgeError> {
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
        if expires_at.as_millis() != expected_expiry {
            return Err(bridge_error(
                BridgeErrorCode::ConfirmationExpired,
                BridgeStage::Preview,
                false,
                "preview expiry must equal issue time plus exactly 300000 ms",
            ));
        }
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
        Ok(Self {
            binding,
            canonical_payload: payload,
            digest,
            nonce: nonce.to_string(),
            issued_at,
            expires_at,
        })
    }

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

    /// Build the persisted single-step preview record for this preview.
    pub fn record(
        &self,
        revision: Revision,
        state: BridgePreviewState,
    ) -> Result<BridgePreviewRecord, BridgeError> {
        BridgePreviewRecord::new(
            self.digest,
            self.binding.transfer_id.clone(),
            self.binding.source_request_id.clone(),
            self.binding.step,
            self.binding.route,
            self.binding.amount,
            self.binding.mode,
            self.binding.fee_bound,
            self.binding.recipient.clone(),
            self.binding.message_id,
            self.canonical_payload.clone(),
            self.nonce.clone(),
            self.issued_at,
            self.expires_at,
            revision,
            state,
        )
        .map_err(|_| contract_violation())
    }
}

/// Recompute the canonical digest of a persisted preview record and check that
/// its payload, digest and fixed TTL agree.
pub(crate) fn verify_record_payload(record: &BridgePreviewRecord) -> Result<(), BridgeError> {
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
