//! Solana transaction compiler plugin: canonical legacy/v0/ALT message
//! compilation through the single CompilePosition operation, address lookup
//! table resolution/decompression, the 1,232-byte signed transaction size
//! check, SHA-256 message digests, message/transaction decoding through the
//! single DecodeMessage and DecodeTransaction operations, and local strict
//! Ed25519 signature verification/freezing through the single VerifyFrozen
//! operation (including the v2 position-plan v0 compile and single-signer
//! verification path).
//!
//! The program allowlist is KLend/ComputeBudget/ATA only; bridge CCTP
//! instructions and programs never enter this position compile path.
//!
//! All codec, key-ordering, lookup-table and signature helpers are crate
//! private. External callers use the task machines and declared boundary types
//! only:
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::compile::compile_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::decode::decode_transaction;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::codec::encode_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::sign::verify_signature;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::task::CompilePositionTask;
//! let _ = CompilePositionTask { hidden: () };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::task::VerifyFrozenTask;
//! let _ = VerifyFrozenTask { hidden: () };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::position::compile_position_plan;
//! ```
//!
//! The old dual TransactionAssembler/TransactionDecoder entries are withdrawn;
//! the three closed operations are the only task entries:
//!
//! ```compile_fail
//! use uniclaviger_solana_tx::{TransactionAssembler, TransactionDecoder};
//! ```

mod codec;
mod compile;
mod decode;
mod position;
mod sign;

#[cfg(test)]
mod tests;

/// Public task machines, request/outcome shapes and task handles.
pub mod task;

pub use task::{
    AssembleRequest, CompilePositionInput, CompilePositionOutcome, CompilePositionTask,
    CompileRequest, CompileResultClass, DecodeMessageOutcome, DecodeMessageResultClass,
    DecodeMessageTask, DecodeRequest, DecodeTransactionInput, DecodeTransactionOutcome,
    DecodeTransactionResultClass, DecodeTransactionTask, DecodedInstruction, DecodedLookupTable,
    DecodedMessage, DecodedTransaction, LookupTable, MessageVersion, TransactionError,
    VerifyFrozenInput, VerifyFrozenOutcome, VerifyFrozenResultClass, VerifyFrozenTask,
    compile_position_flow, decode_message_flow, decode_transaction_flow, verify_frozen_flow,
};
