//! Solana transaction compiler plugin: canonical legacy/v0/ALT message
//! compilation through the single CompilePosition operation, address lookup
//! table resolution/decompression, the 1,232-byte signed transaction size
//! check, SHA-256 message digests, decoding and local Ed25519 signature
//! assembly/verification, including the v2 position-plan v0 compile and
//! single-signer verification path.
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
//! use uniclaviger_solana_tx::position::compile_position_plan;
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
    AssembleOutcome, AssembleRequest, AssembleResultClass, CompilePositionInput,
    CompilePositionOutcome, CompilePositionTask, CompileRequest, CompileResultClass, DecodeOutcome,
    DecodeRequest, DecodeResultClass, DecodedInstruction, DecodedLookupTable, DecodedMessage,
    DecodedTransaction, LookupTable, MessageVersion, TransactionAssembler, TransactionDecoder,
    TransactionError, assemble_flow, compile_position_flow, decode_flow,
};
