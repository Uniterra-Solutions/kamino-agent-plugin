//! Public task boundary for Solana transaction compilation, decoding, digest
//! calculation, signed-transaction assembly and signature verification.
//!
//! All wire-level helpers, key ordering, address table decompression and
//! signature checks live in private modules; callers use these task machines
//! and the declared request/outcome shapes only.

use base64::Engine as _;
use sha2::{Digest, Sha256};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{PositionExecution, PositionPlan};
use uniclaviger_data::shapes::{AccountId, SafeError, SafeErrorCode};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey, TransactionPlan,
    UnsignedMessage, WriteErrorCode,
};
use uniclaviger_kernel::machine;

use crate::codec::encode_message;
use crate::compile::{check_signed_size, compile_prepared, validate_request};
use crate::decode::{decode_message_bytes, decode_transaction_bytes};
use crate::position::compile_position_plan;
use crate::sign::{assemble_position_signed, assemble_signed};

machine! {
    /// CompilePosition operation: validate the full envelope, compile legacy,
    /// v0 or address-lookup-table messages through the fixed program allowlist,
    /// enforce the unique payer/signer rules, encode and apply the 1,232-byte
    /// signed transaction bound -> terminal. Every other cell is an explicit
    /// reject returning `None`.
    pub compile_position_flow {
        initial: Accepted;
        states { Accepted, Validating, Compiling, Encoding, Finalizing }
        terminal { Compiled, Rejected, TooLarge }
        events {
            Accept, ValidateOk, CompileOk, EncodeOk, Reject, TooLarge,
            ReachCompiled, ReachRejected, ReachTooLarge
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                ValidateOk => Compiling,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Compiling {
                CompileOk => Encoding,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Encoding {
                EncodeOk => Finalizing,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Finalizing {
                ReachCompiled => Compiled,
                ReachRejected => Rejected,
                ReachTooLarge => TooLarge,
            }
        }
        reject {
            Accepted {
                ValidateOk, CompileOk, EncodeOk, Reject, TooLarge,
                ReachCompiled, ReachRejected, ReachTooLarge
            }
            Validating {
                Accept, CompileOk, EncodeOk, ReachCompiled, ReachRejected,
                ReachTooLarge
            }
            Compiling {
                Accept, ValidateOk, EncodeOk, ReachCompiled, ReachRejected,
                ReachTooLarge
            }
            Encoding {
                Accept, ValidateOk, CompileOk, ReachCompiled, ReachRejected,
                ReachTooLarge
            }
            Finalizing {
                Accept, ValidateOk, CompileOk, EncodeOk, Reject, TooLarge
            }
        }
    }
}

machine! {
    /// VerifyFrozen operation: locally verify one Ed25519 signature against
    /// the exact message bytes and either the caller-supplied confirmed fee
    /// payer or the message's unique v0 position payer, then freeze the signed
    /// transaction envelope. Every other cell is an explicit reject returning
    /// `None`.
    pub verify_frozen_flow {
        initial: Accepted;
        states { Accepted, Working, Finalizing }
        terminal { Frozen, Rejected, TooLarge }
        events {
            Accept, Assembled, Reject, TooLarge,
            ReachFrozen, ReachRejected, ReachTooLarge
        }
        open {}
        transitions {
            Accepted {
                Accept => Working,
            }
            Working {
                Assembled => Finalizing,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Finalizing {
                ReachFrozen => Frozen,
                ReachRejected => Rejected,
                ReachTooLarge => TooLarge,
            }
        }
        reject {
            Accepted {
                Assembled, Reject, TooLarge, ReachFrozen, ReachRejected, ReachTooLarge
            }
            Working {
                Accept, ReachFrozen, ReachRejected, ReachTooLarge
            }
            Finalizing {
                Accept, Assembled, Reject, TooLarge
            }
        }
    }
}

machine! {
    /// DecodeMessage operation: decode one serialized legacy/v0 message with
    /// address-table decompression and canonical validation. Every other cell
    /// is an explicit reject returning `None`.
    pub decode_message_flow {
        initial: Accepted;
        states { Accepted, Decoding, Finalizing }
        terminal { Decoded, Rejected, TooLarge }
        events {
            Accept, DecodeOk, Reject, TooLarge,
            ReachDecoded, ReachRejected, ReachTooLarge
        }
        open {}
        transitions {
            Accepted {
                Accept => Decoding,
            }
            Decoding {
                DecodeOk => Finalizing,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Finalizing {
                ReachDecoded => Decoded,
                ReachRejected => Rejected,
                ReachTooLarge => TooLarge,
            }
        }
        reject {
            Accepted {
                DecodeOk, Reject, TooLarge, ReachDecoded, ReachRejected, ReachTooLarge
            }
            Decoding {
                Accept, ReachDecoded, ReachRejected, ReachTooLarge
            }
            Finalizing {
                Accept, DecodeOk, Reject, TooLarge
            }
        }
    }
}

machine! {
    /// DecodeTransaction operation: decode one serialized signed transaction
    /// from raw bytes or base64 text with address-table decompression and
    /// canonical validation. Every other cell is an explicit reject returning
    /// `None`.
    pub decode_transaction_flow {
        initial: Accepted;
        states { Accepted, Decoding, Finalizing }
        terminal { Decoded, Rejected, TooLarge }
        events {
            Accept, DecodeOk, Reject, TooLarge,
            ReachDecoded, ReachRejected, ReachTooLarge
        }
        open {}
        transitions {
            Accepted {
                Accept => Decoding,
            }
            Decoding {
                DecodeOk => Finalizing,
                Reject => Finalizing,
                TooLarge => Finalizing,
            }
            Finalizing {
                ReachDecoded => Decoded,
                ReachRejected => Rejected,
                ReachTooLarge => TooLarge,
            }
        }
        reject {
            Accepted {
                DecodeOk, Reject, TooLarge, ReachDecoded, ReachRejected, ReachTooLarge
            }
            Decoding {
                Accept, ReachDecoded, ReachRejected, ReachTooLarge
            }
            Finalizing {
                Accept, DecodeOk, Reject, TooLarge
            }
        }
    }
}

/// Message format version recognized by the compiler and decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageVersion {
    Legacy,
    V0,
}

/// Fixed transaction-layer rejection classes. No variant carries raw input,
/// key material or untrusted text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransactionError {
    UnsupportedMessageVersion,
    InvalidAccountAddress,
    InvalidBlockhash,
    UnknownProgram,
    ProgramIdMismatch,
    MissingSigner,
    FeePayerNotSigner,
    FeePayerIsProgram,
    FeePayerMismatch,
    DuplicateAccountConflict,
    TooManyAccounts,
    InstructionDataTooLarge,
    LookupTableInvalid,
    LookupTableMissing,
    LookupTableNotInPlan,
    TransactionTooLarge,
    MalformedMessage,
    MalformedTransaction,
    SignatureInvalid,
    SignerMismatch,
    UnsupportedMultiSigner,
    MessageDigestMismatch,
}

impl TransactionError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedMessageVersion => "UnsupportedMessageVersion",
            Self::InvalidAccountAddress => "InvalidAccountAddress",
            Self::InvalidBlockhash => "InvalidBlockhash",
            Self::UnknownProgram => "UnknownProgram",
            Self::ProgramIdMismatch => "ProgramIdMismatch",
            Self::MissingSigner => "MissingSigner",
            Self::FeePayerNotSigner => "FeePayerNotSigner",
            Self::FeePayerIsProgram => "FeePayerIsProgram",
            Self::FeePayerMismatch => "FeePayerMismatch",
            Self::DuplicateAccountConflict => "DuplicateAccountConflict",
            Self::TooManyAccounts => "TooManyAccounts",
            Self::InstructionDataTooLarge => "InstructionDataTooLarge",
            Self::LookupTableInvalid => "LookupTableInvalid",
            Self::LookupTableMissing => "LookupTableMissing",
            Self::LookupTableNotInPlan => "LookupTableNotInPlan",
            Self::TransactionTooLarge => "TransactionTooLarge",
            Self::MalformedMessage => "MalformedMessage",
            Self::MalformedTransaction => "MalformedTransaction",
            Self::SignatureInvalid => "SignatureInvalid",
            Self::SignerMismatch => "SignerMismatch",
            Self::UnsupportedMultiSigner => "UnsupportedMultiSigner",
            Self::MessageDigestMismatch => "MessageDigestMismatch",
        }
    }

    pub const fn is_too_large(self) -> bool {
        matches!(
            self,
            Self::TooManyAccounts | Self::InstructionDataTooLarge | Self::TransactionTooLarge
        )
    }

    /// Map the transaction-layer failure to the fixed write error enum.
    pub const fn write_error_code(self) -> WriteErrorCode {
        match self {
            Self::TooManyAccounts | Self::InstructionDataTooLarge | Self::TransactionTooLarge => {
                WriteErrorCode::TransactionTooLarge
            }
            Self::MissingSigner
            | Self::FeePayerNotSigner
            | Self::FeePayerIsProgram
            | Self::FeePayerMismatch
            | Self::SignerMismatch
            | Self::SignatureInvalid
            | Self::UnsupportedMultiSigner => WriteErrorCode::SignerIdentityMismatch,
            Self::UnsupportedMessageVersion => WriteErrorCode::UnsupportedOperation,
            _ => WriteErrorCode::ContractViolation,
        }
    }

    fn to_safe_error(self) -> SafeError {
        SafeError::new(SafeErrorCode::InvalidInput, self.as_str())
    }
}

impl std::fmt::Display for TransactionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for TransactionError {}

/// One resolved address lookup table supplied to compilation or decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupTable {
    pub key: AccountId,
    pub addresses: Vec<AccountId>,
}

/// Compile request envelope carrying the fresh blockhash, fee payer and the
/// resolved lookup tables bound by `TransactionPlan::lookup_table_addresses`.
///
/// T1's `TransactionPlan` intentionally contains only verifiable plan data and
/// no blockhash/fee payer/lookup contents; this plugin-local envelope supplies
/// those volatile inputs without changing the T1 contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileRequest {
    pub plan: TransactionPlan,
    pub fee_payer: AccountId,
    pub recent_blockhash: String,
    pub lookup_tables: Vec<LookupTable>,
}

/// CompilePosition input contract: either the full legacy/v0/ALT
/// `TransactionPlan` compile envelope or one v2 `PositionPlan` with its fresh
/// recent blockhash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompilePositionInput {
    Transaction(CompileRequest),
    Position(PositionPlan, String),
}

/// CompilePosition task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompileResultClass {
    Compiled,
    Rejected,
    TooLarge,
}

impl CompileResultClass {
    pub fn terminal_state(self) -> compile_position_flow::State {
        match self {
            Self::Compiled => compile_position_flow::State::Compiled,
            Self::Rejected => compile_position_flow::State::Rejected,
            Self::TooLarge => compile_position_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: compile_position_flow::State) -> Option<Self> {
        match state {
            compile_position_flow::State::Compiled => Some(Self::Compiled),
            compile_position_flow::State::Rejected => Some(Self::Rejected),
            compile_position_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// Outcome of one CompilePosition operation invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilePositionOutcome {
    pub terminal: compile_position_flow::State,
    pub result_class: CompileResultClass,
    pub message: Option<UnsignedMessage>,
    pub message_digest: Option<MessageDigest>,
    pub execution: Option<PositionExecution>,
    pub error: Option<TransactionError>,
}

impl CompilePositionOutcome {
    pub fn into_message_result(self) -> Result<UnsignedMessage, TransactionError> {
        match (self.message, self.error) {
            (Some(message), _) => Ok(message),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedMessage),
        }
    }

    pub fn into_position_result(self) -> Result<PositionExecution, TransactionError> {
        match (self.execution, self.error) {
            (Some(execution), _) => Ok(execution),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedMessage),
        }
    }

    pub fn into_message_process_result(self) -> ProcessResult<UnsignedMessage> {
        match (self.message, self.error) {
            (Some(message), _) => ProcessResult::Completed(message),
            (None, Some(error)) => ProcessResult::Failed(error.to_safe_error()),
            (None, None) => {
                ProcessResult::Failed(TransactionError::MalformedMessage.to_safe_error())
            }
        }
    }
}

/// The single public CompilePosition operation handle: one closed machine
/// compiles either a full legacy/v0/ALT transaction envelope or one v2
/// position plan with the fixed payer/signer, program allowset and 1,232-byte
/// limit.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CompilePositionTask;

impl CompilePositionTask {
    pub fn new() -> Self {
        Self
    }

    pub fn compile(&self, input: &CompilePositionInput) -> CompilePositionOutcome {
        match input {
            CompilePositionInput::Transaction(request) => self.compile_transaction(request),
            CompilePositionInput::Position(plan, recent_blockhash) => {
                self.compile_position_plan(plan, recent_blockhash)
            }
        }
    }

    fn compile_transaction(&self, request: &CompileRequest) -> CompilePositionOutcome {
        let mut state = step_compile(
            compile_position_flow::State::Accepted,
            compile_position_flow::Event::Accept,
        );
        let prepared = match validate_request(request) {
            Ok(prepared) => {
                state = step_compile(state, compile_position_flow::Event::ValidateOk);
                prepared
            }
            Err(error) => return compile_error(state, error),
        };
        let raw = match compile_prepared(&prepared) {
            Ok(raw) => {
                state = step_compile(state, compile_position_flow::Event::CompileOk);
                raw
            }
            Err(error) => return compile_error(state, error),
        };
        let bytes = match encode_message(&raw) {
            Ok(bytes) => bytes,
            Err(error) => return compile_error(state, error),
        };
        if let Err(error) = check_signed_size(bytes.len(), prepared.num_signers()) {
            return compile_error(state, error);
        }
        let message = match UnsignedMessage::new(bytes) {
            Ok(message) => message,
            Err(_) => return compile_error(state, TransactionError::TransactionTooLarge),
        };
        let digest = message_digest(message.bytes());
        state = step_compile(state, compile_position_flow::Event::EncodeOk);
        state = step_compile(state, compile_position_flow::Event::ReachCompiled);
        debug_assert_eq!(state, CompileResultClass::Compiled.terminal_state());
        CompilePositionOutcome {
            terminal: state,
            result_class: CompileResultClass::Compiled,
            message: Some(message),
            message_digest: Some(digest),
            execution: None,
            error: None,
        }
    }

    fn compile_position_plan(
        &self,
        plan: &PositionPlan,
        recent_blockhash: &str,
    ) -> CompilePositionOutcome {
        let mut state = step_compile(
            compile_position_flow::State::Accepted,
            compile_position_flow::Event::Accept,
        );
        let (message, digest) = match compile_position_plan(plan, recent_blockhash) {
            Ok(compiled) => compiled,
            Err(error) => return compile_error(state, error),
        };
        let execution = match PositionExecution::new(message.clone(), digest, None, None) {
            Ok(execution) => execution,
            Err(_) => return compile_error(state, TransactionError::MalformedMessage),
        };
        state = step_compile(state, compile_position_flow::Event::ValidateOk);
        state = step_compile(state, compile_position_flow::Event::CompileOk);
        state = step_compile(state, compile_position_flow::Event::EncodeOk);
        state = step_compile(state, compile_position_flow::Event::ReachCompiled);
        debug_assert_eq!(state, CompileResultClass::Compiled.terminal_state());
        CompilePositionOutcome {
            terminal: state,
            result_class: CompileResultClass::Compiled,
            message: Some(message),
            message_digest: Some(digest),
            execution: Some(execution),
            error: None,
        }
    }
}

fn step_compile(
    state: compile_position_flow::State,
    event: compile_position_flow::Event,
) -> compile_position_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("compile_position_flow has no cell from {state:?} on {event:?}"))
}

fn compile_error(
    state: compile_position_flow::State,
    error: TransactionError,
) -> CompilePositionOutcome {
    let too_large = error.is_too_large();
    let event = if too_large {
        compile_position_flow::Event::TooLarge
    } else {
        compile_position_flow::Event::Reject
    };
    let mut state = step_compile(state, event);
    let reach = if too_large {
        compile_position_flow::Event::ReachTooLarge
    } else {
        compile_position_flow::Event::ReachRejected
    };
    state = step_compile(state, reach);
    let result_class = if too_large {
        CompileResultClass::TooLarge
    } else {
        CompileResultClass::Rejected
    };
    debug_assert_eq!(state, result_class.terminal_state());
    CompilePositionOutcome {
        terminal: state,
        result_class,
        message: None,
        message_digest: None,
        execution: None,
        error: Some(error),
    }
}

fn message_digest(bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(bytes);
    let mut array = [0u8; 32];
    array.copy_from_slice(&hash);
    MessageDigest::from_bytes(array)
}

/// Input to one VerifyFrozen operation: either the full generic assembly
/// request with an explicit confirmed fee payer and signer public key, or one
/// v2 position unsigned message with its signature whose unique payer/signer
/// is derived from the message itself. Both inputs have independent semantics
/// and share the single local verification and freeze entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembleRequest {
    pub unsigned_message: UnsignedMessage,
    pub signature: SignatureBytes,
    pub signer_public_key: SignerPublicKey,
    pub expected_fee_payer: AccountId,
}

/// VerifyFrozen operation input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyFrozenInput {
    Assemble(AssembleRequest),
    Position(UnsignedMessage, SignatureBytes),
}

/// VerifyFrozen task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifyFrozenResultClass {
    Frozen,
    Rejected,
    TooLarge,
}

impl VerifyFrozenResultClass {
    pub fn terminal_state(self) -> verify_frozen_flow::State {
        match self {
            Self::Frozen => verify_frozen_flow::State::Frozen,
            Self::Rejected => verify_frozen_flow::State::Rejected,
            Self::TooLarge => verify_frozen_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: verify_frozen_flow::State) -> Option<Self> {
        match state {
            verify_frozen_flow::State::Frozen => Some(Self::Frozen),
            verify_frozen_flow::State::Rejected => Some(Self::Rejected),
            verify_frozen_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// Outcome of one VerifyFrozen operation invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyFrozenOutcome {
    pub terminal: verify_frozen_flow::State,
    pub result_class: VerifyFrozenResultClass,
    pub signed_transaction: Option<SignedTransaction>,
    pub error: Option<TransactionError>,
}

impl VerifyFrozenOutcome {
    pub fn into_result(self) -> Result<SignedTransaction, TransactionError> {
        match (self.signed_transaction, self.error) {
            (Some(transaction), _) => Ok(transaction),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedTransaction),
        }
    }
}

/// The single public VerifyFrozen operation handle: one closed machine
/// performs local strict Ed25519 verification and freezes the exact signed
/// transaction envelope for either independent input shape.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerifyFrozenTask;

impl VerifyFrozenTask {
    pub fn new() -> Self {
        Self
    }

    pub fn verify(&self, input: &VerifyFrozenInput) -> VerifyFrozenOutcome {
        let state = step_verify_frozen(
            verify_frozen_flow::State::Accepted,
            verify_frozen_flow::Event::Accept,
        );
        let result = match input {
            VerifyFrozenInput::Assemble(request) => assemble_signed(request),
            VerifyFrozenInput::Position(unsigned_message, signature) => {
                assemble_position_signed(unsigned_message, *signature)
            }
        };
        finish_verify_frozen(state, result)
    }
}

fn finish_verify_frozen(
    mut state: verify_frozen_flow::State,
    result: Result<SignedTransaction, TransactionError>,
) -> VerifyFrozenOutcome {
    match result {
        Ok(transaction) => {
            state = step_verify_frozen(state, verify_frozen_flow::Event::Assembled);
            state = step_verify_frozen(state, verify_frozen_flow::Event::ReachFrozen);
            debug_assert_eq!(state, VerifyFrozenResultClass::Frozen.terminal_state());
            VerifyFrozenOutcome {
                terminal: state,
                result_class: VerifyFrozenResultClass::Frozen,
                signed_transaction: Some(transaction),
                error: None,
            }
        }
        Err(error) => {
            let too_large = error.is_too_large();
            state = step_verify_frozen(
                state,
                if too_large {
                    verify_frozen_flow::Event::TooLarge
                } else {
                    verify_frozen_flow::Event::Reject
                },
            );
            state = step_verify_frozen(
                state,
                if too_large {
                    verify_frozen_flow::Event::ReachTooLarge
                } else {
                    verify_frozen_flow::Event::ReachRejected
                },
            );
            let result_class = if too_large {
                VerifyFrozenResultClass::TooLarge
            } else {
                VerifyFrozenResultClass::Rejected
            };
            debug_assert_eq!(state, result_class.terminal_state());
            VerifyFrozenOutcome {
                terminal: state,
                result_class,
                signed_transaction: None,
                error: Some(error),
            }
        }
    }
}

fn step_verify_frozen(
    state: verify_frozen_flow::State,
    event: verify_frozen_flow::Event,
) -> verify_frozen_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("verify_frozen_flow has no cell from {state:?} on {event:?}"))
}

/// Request for decoding one serialized message or signed transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeRequest {
    pub bytes: Vec<u8>,
    pub lookup_tables: Vec<LookupTable>,
}

/// One decoded instruction after address resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedInstruction {
    pub program_id: AccountId,
    pub accounts: Vec<AccountId>,
    pub data: Vec<u8>,
}

/// One declared address-table lookup entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedLookupTable {
    pub table: AccountId,
    pub writable_indexes: Vec<u8>,
    pub readonly_indexes: Vec<u8>,
}

/// Decoded message with address-table lookups decompressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedMessage {
    pub version: MessageVersion,
    pub num_required_signatures: u8,
    pub num_readonly_signed_accounts: u8,
    pub num_readonly_unsigned_accounts: u8,
    pub fee_payer: AccountId,
    pub account_keys: Vec<AccountId>,
    pub loaded_writable: Vec<AccountId>,
    pub loaded_readonly: Vec<AccountId>,
    pub required_signers: Vec<AccountId>,
    pub recent_blockhash: String,
    pub instructions: Vec<DecodedInstruction>,
    pub lookup_tables: Vec<DecodedLookupTable>,
    pub message_digest: MessageDigest,
}

/// Decoded signed transaction (signature verification is not implied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedTransaction {
    pub signatures: Vec<SignatureBytes>,
    pub message: DecodedMessage,
}

/// Input to one DecodeTransaction operation: either raw serialized signed
/// transaction bytes with lookup tables, or base64 encoded transaction bytes
/// for read-only inspection/debugging. Neither input signs or authorizes the
/// payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeTransactionInput {
    Bytes(DecodeRequest),
    Encoded {
        encoded: String,
        lookup_tables: Vec<LookupTable>,
    },
}

/// DecodeMessage task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeMessageResultClass {
    Decoded,
    Rejected,
    TooLarge,
}

impl DecodeMessageResultClass {
    pub fn terminal_state(self) -> decode_message_flow::State {
        match self {
            Self::Decoded => decode_message_flow::State::Decoded,
            Self::Rejected => decode_message_flow::State::Rejected,
            Self::TooLarge => decode_message_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: decode_message_flow::State) -> Option<Self> {
        match state {
            decode_message_flow::State::Decoded => Some(Self::Decoded),
            decode_message_flow::State::Rejected => Some(Self::Rejected),
            decode_message_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// DecodeTransaction task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeTransactionResultClass {
    Decoded,
    Rejected,
    TooLarge,
}

impl DecodeTransactionResultClass {
    pub fn terminal_state(self) -> decode_transaction_flow::State {
        match self {
            Self::Decoded => decode_transaction_flow::State::Decoded,
            Self::Rejected => decode_transaction_flow::State::Rejected,
            Self::TooLarge => decode_transaction_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: decode_transaction_flow::State) -> Option<Self> {
        match state {
            decode_transaction_flow::State::Decoded => Some(Self::Decoded),
            decode_transaction_flow::State::Rejected => Some(Self::Rejected),
            decode_transaction_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// Outcome of one DecodeMessage operation invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeMessageOutcome {
    pub terminal: decode_message_flow::State,
    pub result_class: DecodeMessageResultClass,
    pub decoded: Option<DecodedMessage>,
    pub error: Option<TransactionError>,
}

impl DecodeMessageOutcome {
    pub fn into_result(self) -> Result<DecodedMessage, TransactionError> {
        match (self.decoded, self.error) {
            (Some(decoded), _) => Ok(decoded),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedMessage),
        }
    }
}

/// Outcome of one DecodeTransaction operation invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeTransactionOutcome {
    pub terminal: decode_transaction_flow::State,
    pub result_class: DecodeTransactionResultClass,
    pub decoded: Option<DecodedTransaction>,
    pub error: Option<TransactionError>,
}

impl DecodeTransactionOutcome {
    pub fn into_result(self) -> Result<DecodedTransaction, TransactionError> {
        match (self.decoded, self.error) {
            (Some(decoded), _) => Ok(decoded),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedMessage),
        }
    }
}

/// The single public DecodeMessage operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecodeMessageTask;

impl DecodeMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_message(&self, request: &DecodeRequest) -> DecodeMessageOutcome {
        run_decode_message(|| decode_message_bytes(&request.bytes, &request.lookup_tables))
    }
}

/// The single public DecodeTransaction operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecodeTransactionTask;

impl DecodeTransactionTask {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_transaction(&self, input: &DecodeTransactionInput) -> DecodeTransactionOutcome {
        run_decode_transaction(|| match input {
            DecodeTransactionInput::Bytes(request) => {
                decode_transaction_bytes(&request.bytes, &request.lookup_tables)
            }
            DecodeTransactionInput::Encoded {
                encoded,
                lookup_tables,
            } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded.trim())
                    .map_err(|_| TransactionError::MalformedTransaction)?;
                decode_transaction_bytes(&bytes, lookup_tables)
            }
        })
    }
}

fn step_decode_message(
    state: decode_message_flow::State,
    event: decode_message_flow::Event,
) -> decode_message_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("decode_message_flow has no cell from {state:?} on {event:?}"))
}

fn run_decode_message(
    decode: impl FnOnce() -> Result<DecodedMessage, TransactionError>,
) -> DecodeMessageOutcome {
    let mut state = step_decode_message(
        decode_message_flow::State::Accepted,
        decode_message_flow::Event::Accept,
    );
    match decode() {
        Ok(decoded) => {
            state = step_decode_message(state, decode_message_flow::Event::DecodeOk);
            state = step_decode_message(state, decode_message_flow::Event::ReachDecoded);
            debug_assert_eq!(state, DecodeMessageResultClass::Decoded.terminal_state());
            DecodeMessageOutcome {
                terminal: state,
                result_class: DecodeMessageResultClass::Decoded,
                decoded: Some(decoded),
                error: None,
            }
        }
        Err(error) => {
            let too_large = error.is_too_large();
            state = step_decode_message(
                state,
                if too_large {
                    decode_message_flow::Event::TooLarge
                } else {
                    decode_message_flow::Event::Reject
                },
            );
            state = step_decode_message(
                state,
                if too_large {
                    decode_message_flow::Event::ReachTooLarge
                } else {
                    decode_message_flow::Event::ReachRejected
                },
            );
            let result_class = if too_large {
                DecodeMessageResultClass::TooLarge
            } else {
                DecodeMessageResultClass::Rejected
            };
            debug_assert_eq!(state, result_class.terminal_state());
            DecodeMessageOutcome {
                terminal: state,
                result_class,
                decoded: None,
                error: Some(error),
            }
        }
    }
}

fn step_decode_transaction(
    state: decode_transaction_flow::State,
    event: decode_transaction_flow::Event,
) -> decode_transaction_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!("decode_transaction_flow has no cell from {state:?} on {event:?}")
    })
}

fn run_decode_transaction(
    decode: impl FnOnce() -> Result<DecodedTransaction, TransactionError>,
) -> DecodeTransactionOutcome {
    let mut state = step_decode_transaction(
        decode_transaction_flow::State::Accepted,
        decode_transaction_flow::Event::Accept,
    );
    match decode() {
        Ok(decoded) => {
            state = step_decode_transaction(state, decode_transaction_flow::Event::DecodeOk);
            state = step_decode_transaction(state, decode_transaction_flow::Event::ReachDecoded);
            debug_assert_eq!(
                state,
                DecodeTransactionResultClass::Decoded.terminal_state()
            );
            DecodeTransactionOutcome {
                terminal: state,
                result_class: DecodeTransactionResultClass::Decoded,
                decoded: Some(decoded),
                error: None,
            }
        }
        Err(error) => {
            let too_large = error.is_too_large();
            state = step_decode_transaction(
                state,
                if too_large {
                    decode_transaction_flow::Event::TooLarge
                } else {
                    decode_transaction_flow::Event::Reject
                },
            );
            state = step_decode_transaction(
                state,
                if too_large {
                    decode_transaction_flow::Event::ReachTooLarge
                } else {
                    decode_transaction_flow::Event::ReachRejected
                },
            );
            let result_class = if too_large {
                DecodeTransactionResultClass::TooLarge
            } else {
                DecodeTransactionResultClass::Rejected
            };
            debug_assert_eq!(state, result_class.terminal_state());
            DecodeTransactionOutcome {
                terminal: state,
                result_class,
                decoded: None,
                error: Some(error),
            }
        }
    }
}
