//! Solana CCTP V2 plugin: program/account layout, native USDC mint and ATA
//! checks, CCTP message/event extraction, burn/receive instruction planning,
//! explicit fee/rent checks, canonical legacy Solana message encoding, local
//! Ed25519 verification over frozen bytes and the chain-neutral
//! `FrozenSignedBytes` envelope.
//!
//! The plugin never signs, broadcasts, creates an associated token account,
//! spawns or funds a destination payer, accepts another mint, calls the network
//! directly or touches the KLend-only `solana-tx` enum/compile path.
//!
//! Only the task machine, task handle and declared boundary types are public;
//! program, ATA, message, instruction, event and fee helpers stay internal:
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::program::deposit_for_burn;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::ata::derive_associated_token_address;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::message::parse_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::instruction::compile_legacy_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::event::parse_message_sent_account;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::fee::assess_fee_quote;
//! ```
//!
//! Private plan fields cannot be constructed from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_solana_cctp::BurnPlan;
//!
//! fn main() {
//!     let _plan = BurnPlan { owner: unreachable!() };
//! }
//! ```

mod ata;
mod event;
mod fee;
mod instruction;
mod message;
mod program;

/// Solana CCTP V2 task machine and declared boundary types.
pub mod task;

pub use task::{
    AssembleBurnInput, AssembleBurnOutcome, AssembleBurnTask, AssembleReceiveInput,
    AssembleReceiveOutcome, AssembleReceiveTask, AssessFeesInput, AssessFeesOutcome,
    AssessFeesTask, BurnPlan, BurnPlanRequest, CctpAccountMeta, CctpInstructionView, CctpPlan,
    CctpSignerSignature, CheckEventAccountInput, CheckEventAccountOutcome, CheckEventAccountTask,
    CompileInput, CompileOutcome, CompileTask, CompiledCctpTransaction, EventAccountStatus,
    ExtractReceivedInput, ExtractReceivedOutcome, ExtractReceivedTask, ExtractSentInput,
    ExtractSentOutcome, ExtractSentTask, ExtractedCctpMessage, MatchEventTemplateInput,
    MatchEventTemplateOutcome, MatchEventTemplateTask, MessageReceivedEvent, MessageSentEvent,
    ObservedSolanaAccount, ObservedSolanaInstruction, ObservedSolanaTransaction, ParseMessageInput,
    ParseMessageOutcome, ParseMessageTask, PlanBurnInput, PlanBurnOutcome, PlanBurnTask,
    PlanReceiveInput, PlanReceiveOutcome, PlanReceiveTask, ReceivePlan, ReceivePlanRequest,
    ResolveRecipientInput, ResolveRecipientOutcome, ResolveRecipientTask, SolanaCctpTask,
    SolanaFeeAccount, SolanaFeeAssessment, SolanaFeeQuote, VerifiedSolanaTransaction,
    VerifyFrozenInput, VerifyFrozenOutcome, VerifyFrozenTask, VerifySignatureInput,
    VerifySignatureOutcome, VerifySignatureTask, assemble_burn_flow, assemble_receive_flow,
    assess_fees_flow, check_event_account_flow, compile_flow, extract_received_flow,
    extract_sent_flow, match_event_template_flow, parse_message_flow, plan_burn_flow,
    plan_receive_flow, resolve_recipient_flow, solana_cctp_flow, verify_frozen_flow,
    verify_signature_flow,
};
