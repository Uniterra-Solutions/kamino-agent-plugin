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
    /// Signed-transaction assembly and verification task.
    pub assemble_flow {
        initial: Accepted;
        states { Accepted, Working, Finalizing }
        terminal { Signed, Rejected, TooLarge }
        events {
            Accept, Assembled, Reject, TooLarge,
            ReachSigned, ReachRejected, ReachTooLarge
        }
        open { Accepted, Working, Finalizing }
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
                ReachSigned => Signed,
                ReachRejected => Rejected,
                ReachTooLarge => TooLarge,
            }
        }
    }
}

machine! {
    /// Message / signed-transaction decoding task.
    pub decode_flow {
        initial: Accepted;
        states { Accepted, Decoding, Finalizing }
        terminal { Decoded, Rejected, TooLarge }
        events {
            Accept, DecodeOk, Reject, TooLarge,
            ReachDecoded, ReachRejected, ReachTooLarge
        }
        open { Accepted, Decoding, Finalizing }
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

    pub fn into_position_process_result(self) -> ProcessResult<PositionExecution> {
        match (self.execution, self.error) {
            (Some(execution), _) => ProcessResult::Completed(execution),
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

/// Assemble and locally verify one signature into a frozen signed transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembleRequest {
    pub unsigned_message: UnsignedMessage,
    pub signature: SignatureBytes,
    pub signer_public_key: SignerPublicKey,
    pub expected_fee_payer: AccountId,
}

/// Assembly task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssembleResultClass {
    Signed,
    Rejected,
    TooLarge,
}

impl AssembleResultClass {
    pub fn terminal_state(self) -> assemble_flow::State {
        match self {
            Self::Signed => assemble_flow::State::Signed,
            Self::Rejected => assemble_flow::State::Rejected,
            Self::TooLarge => assemble_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: assemble_flow::State) -> Option<Self> {
        match state {
            assemble_flow::State::Signed => Some(Self::Signed),
            assemble_flow::State::Rejected => Some(Self::Rejected),
            assemble_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// Outcome of one signed-transaction assembly task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembleOutcome {
    pub terminal: assemble_flow::State,
    pub result_class: AssembleResultClass,
    pub signed_transaction: Option<SignedTransaction>,
    pub error: Option<TransactionError>,
}

impl AssembleOutcome {
    pub fn into_result(self) -> Result<SignedTransaction, TransactionError> {
        match (self.signed_transaction, self.error) {
            (Some(transaction), _) => Ok(transaction),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedTransaction),
        }
    }
}

/// Pure signed-transaction assembler and local signature verifier.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TransactionAssembler;

impl TransactionAssembler {
    pub fn new() -> Self {
        Self
    }

    pub fn assemble(&self, request: &AssembleRequest) -> AssembleOutcome {
        let state = step_assemble(assemble_flow::State::Accepted, assemble_flow::Event::Accept);
        finish_assemble(state, assemble_signed(request))
    }

    /// Assemble and locally verify one v2 position signature against the exact
    /// v0 message bytes and the message's unique payer/signer. The caller only
    /// supplies the unsigned message and signature; the expected signer key is
    /// derived from the message itself.
    pub fn assemble_position(
        &self,
        unsigned_message: &UnsignedMessage,
        signature: SignatureBytes,
    ) -> AssembleOutcome {
        let state = step_assemble(assemble_flow::State::Accepted, assemble_flow::Event::Accept);
        finish_assemble(state, assemble_position_signed(unsigned_message, signature))
    }
}

fn finish_assemble(
    mut state: assemble_flow::State,
    result: Result<SignedTransaction, TransactionError>,
) -> AssembleOutcome {
    match result {
        Ok(transaction) => {
            state = step_assemble(state, assemble_flow::Event::Assembled);
            state = step_assemble(state, assemble_flow::Event::ReachSigned);
            debug_assert_eq!(state, AssembleResultClass::Signed.terminal_state());
            AssembleOutcome {
                terminal: state,
                result_class: AssembleResultClass::Signed,
                signed_transaction: Some(transaction),
                error: None,
            }
        }
        Err(error) => {
            let too_large = error.is_too_large();
            state = step_assemble(
                state,
                if too_large {
                    assemble_flow::Event::TooLarge
                } else {
                    assemble_flow::Event::Reject
                },
            );
            state = step_assemble(
                state,
                if too_large {
                    assemble_flow::Event::ReachTooLarge
                } else {
                    assemble_flow::Event::ReachRejected
                },
            );
            let result_class = if too_large {
                AssembleResultClass::TooLarge
            } else {
                AssembleResultClass::Rejected
            };
            debug_assert_eq!(state, result_class.terminal_state());
            AssembleOutcome {
                terminal: state,
                result_class,
                signed_transaction: None,
                error: Some(error),
            }
        }
    }
}

fn step_assemble(state: assemble_flow::State, event: assemble_flow::Event) -> assemble_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("assemble_flow has no cell from {state:?} on {event:?}"))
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

/// Decode task result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeResultClass {
    Decoded,
    Rejected,
    TooLarge,
}

impl DecodeResultClass {
    pub fn terminal_state(self) -> decode_flow::State {
        match self {
            Self::Decoded => decode_flow::State::Decoded,
            Self::Rejected => decode_flow::State::Rejected,
            Self::TooLarge => decode_flow::State::TooLarge,
        }
    }

    pub fn from_terminal(state: decode_flow::State) -> Option<Self> {
        match state {
            decode_flow::State::Decoded => Some(Self::Decoded),
            decode_flow::State::Rejected => Some(Self::Rejected),
            decode_flow::State::TooLarge => Some(Self::TooLarge),
            _ => None,
        }
    }
}

/// Outcome of one decode task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeOutcome<T> {
    pub terminal: decode_flow::State,
    pub result_class: DecodeResultClass,
    pub decoded: Option<T>,
    pub error: Option<TransactionError>,
}

impl<T> DecodeOutcome<T> {
    pub fn into_result(self) -> Result<T, TransactionError> {
        match (self.decoded, self.error) {
            (Some(decoded), _) => Ok(decoded),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TransactionError::MalformedMessage),
        }
    }
}

/// Pure message and signed-transaction decoder task handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TransactionDecoder;

impl TransactionDecoder {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_message(&self, request: &DecodeRequest) -> DecodeOutcome<DecodedMessage> {
        run_decode(|| decode_message_bytes(&request.bytes, &request.lookup_tables))
    }

    pub fn decode_signed_transaction(
        &self,
        request: &DecodeRequest,
    ) -> DecodeOutcome<DecodedTransaction> {
        run_decode(|| decode_transaction_bytes(&request.bytes, &request.lookup_tables))
    }

    /// Decode base64 transaction bytes for read-only inspection/debugging
    /// (for example when comparing an external KTX payload with a local plan).
    /// Decoding never signs or authorizes the payload.
    pub fn decode_base64_transaction(
        &self,
        encoded: &str,
        lookup_tables: &[LookupTable],
    ) -> DecodeOutcome<DecodedTransaction> {
        run_decode(|| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.trim())
                .map_err(|_| TransactionError::MalformedTransaction)?;
            decode_transaction_bytes(&bytes, lookup_tables)
        })
    }
}

fn step_decode(state: decode_flow::State, event: decode_flow::Event) -> decode_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("decode_flow has no cell from {state:?} on {event:?}"))
}

fn run_decode<T>(decode: impl FnOnce() -> Result<T, TransactionError>) -> DecodeOutcome<T> {
    let mut state = step_decode(decode_flow::State::Accepted, decode_flow::Event::Accept);
    match decode() {
        Ok(decoded) => {
            state = step_decode(state, decode_flow::Event::DecodeOk);
            state = step_decode(state, decode_flow::Event::ReachDecoded);
            debug_assert_eq!(state, DecodeResultClass::Decoded.terminal_state());
            DecodeOutcome {
                terminal: state,
                result_class: DecodeResultClass::Decoded,
                decoded: Some(decoded),
                error: None,
            }
        }
        Err(error) => {
            let too_large = error.is_too_large();
            state = step_decode(
                state,
                if too_large {
                    decode_flow::Event::TooLarge
                } else {
                    decode_flow::Event::Reject
                },
            );
            state = step_decode(
                state,
                if too_large {
                    decode_flow::Event::ReachTooLarge
                } else {
                    decode_flow::Event::ReachRejected
                },
            );
            let result_class = if too_large {
                DecodeResultClass::TooLarge
            } else {
                DecodeResultClass::Rejected
            };
            debug_assert_eq!(state, result_class.terminal_state());
            DecodeOutcome {
                terminal: state,
                result_class,
                decoded: None,
                error: Some(error),
            }
        }
    }
}
