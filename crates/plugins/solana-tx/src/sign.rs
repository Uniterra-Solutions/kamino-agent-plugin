//! Signature digest calculation, signed-transaction assembly and local
//! Ed25519 verification against the confirmed fee payer.

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, SignedTransaction, UnsignedMessage,
};

use crate::codec::{encode_shortvec, parse_account_id, signed_transaction_size};
use crate::decode::decode_message_for_verification;
use crate::task::{AssembleRequest, MessageVersion, TransactionError};

fn message_digest(message_bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(message_bytes);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&hash);
    MessageDigest::from_bytes(bytes)
}

pub(crate) fn assemble_signed(
    request: &AssembleRequest,
) -> Result<SignedTransaction, TransactionError> {
    let message_bytes = request.unsigned_message.bytes();
    if message_bytes.is_empty() {
        return Err(TransactionError::MalformedMessage);
    }

    let expected_fee_payer = parse_account_id(&request.expected_fee_payer)?;
    let signer_bytes = request.signer_public_key.bytes();

    let (num_required_signatures, fee_payer) = decode_message_for_verification(message_bytes)?;
    match num_required_signatures {
        0 => return Err(TransactionError::MissingSigner),
        1 => {}
        _ => return Err(TransactionError::UnsupportedMultiSigner),
    }
    if fee_payer != expected_fee_payer {
        return Err(TransactionError::FeePayerMismatch);
    }
    if signer_bytes != expected_fee_payer {
        return Err(TransactionError::SignerMismatch);
    }

    verify_and_freeze(message_bytes, &signer_bytes, request.signature)
}

/// Verify and assemble one v2 position signature against the exact message
/// bytes and the message's unique payer/signer. V2 messages must be versioned
/// v0 with no address lookup tables and exactly one required signature.
pub(crate) fn assemble_position_signed(
    unsigned_message: &UnsignedMessage,
    signature: SignatureBytes,
) -> Result<SignedTransaction, TransactionError> {
    let message_bytes = unsigned_message.bytes();
    if message_bytes.is_empty() {
        return Err(TransactionError::MalformedMessage);
    }
    let decoded = crate::decode::decode_message_bytes(message_bytes, &[])?;
    if decoded.version != MessageVersion::V0
        || !decoded.lookup_tables.is_empty()
        || !decoded.loaded_writable.is_empty()
        || !decoded.loaded_readonly.is_empty()
    {
        return Err(TransactionError::UnsupportedMessageVersion);
    }
    match decoded.num_required_signatures {
        0 => return Err(TransactionError::MissingSigner),
        1 => {}
        _ => return Err(TransactionError::UnsupportedMultiSigner),
    }
    if decoded.required_signers.len() != 1 || decoded.num_readonly_signed_accounts != 0 {
        return Err(TransactionError::UnsupportedMultiSigner);
    }
    if decoded.fee_payer != decoded.required_signers[0] {
        return Err(TransactionError::FeePayerMismatch);
    }
    let signer_bytes = parse_account_id(&decoded.fee_payer)?;
    verify_and_freeze(message_bytes, &signer_bytes, signature)
}

/// The single local signature verification and freeze step: verify the strict
/// Ed25519 signature against the exact message bytes, apply the 1,232-byte
/// signed envelope bound, encode the one-signature envelope and freeze the
/// signed transaction with its message digest. Wrong keys, wrong bytes, wrong
/// signatures and invalid keys are rejected before any broadcastable handle is
/// produced.
fn verify_and_freeze(
    message_bytes: &[u8],
    signer_bytes: &[u8; 32],
    signature: SignatureBytes,
) -> Result<SignedTransaction, TransactionError> {
    let verifying_key =
        VerifyingKey::from_bytes(signer_bytes).map_err(|_| TransactionError::SignatureInvalid)?;
    let dalek_signature = Signature::from_bytes(&signature.bytes());
    verifying_key
        .verify_strict(message_bytes, &dalek_signature)
        .map_err(|_| TransactionError::SignatureInvalid)?;

    if signed_transaction_size(message_bytes.len(), 1) > MAX_TRANSACTION_BYTES {
        return Err(TransactionError::TransactionTooLarge);
    }

    let mut signed_bytes = Vec::with_capacity(1 + 64 + message_bytes.len());
    signed_bytes.extend_from_slice(&encode_shortvec(1)?);
    signed_bytes.extend_from_slice(&signature.bytes());
    signed_bytes.extend_from_slice(message_bytes);

    let digest = message_digest(message_bytes);
    SignedTransaction::new(signed_bytes, signature, digest)
        .map_err(|_| TransactionError::TransactionTooLarge)
}
