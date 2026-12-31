//! CCTP V2 protocol plugin.
//!
//! Owns CCTP V2 protocol constants, protocol fee/rate calculation,
//! burn-message decode and binding, proof binding, public Iris
//! fee/allowance/attestation queries over an injected HTTP transport, and
//! Standard/Fast protocol quote plus post-submit mode reporting. Amount and
//! fee-bound policy lives in the bridge-transfer CheckProtocolAmount
//! operation. It never builds or signs transactions, never broadcasts, never
//! reads keys and never
//! depends on another plugin.
//!
//! Constant tables, quote arithmetic, message decoding and Iris parsing stay
//! crate private; only the task handles and declared input/answer types are
//! public:
//!
//! ```compile_fail
//! use uniclaviger_cctp::constants::NATIVE_USDC_ETHEREUM;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_cctp::message::decode_and_bind;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_cctp::quote::compute_quote;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_cctp::iris::query_fees;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_cctp::IrisConfig;
//! let _ = IrisConfig { base_url: String::new() };
//! ```

mod constants;
mod iris;
mod message;
mod quote;

pub mod task;

pub use task::{
    BurnMessageExpectation, BurnMessageOutcome, CctpErrorCode, CctpFeeBps,
    CctpMessageResultClass, CctpMessageTask, CctpModeInput, CctpModeOutcome, CctpModeResult,
    CctpProtocolTask, CctpQuoteInput, CctpQuoteOutcome, CctpQuoteResultClass, CctpQuoteTask,
    CctpUsdcAllowance, DecodedBurnMessage, IRIS_ACCEPT_HEADER, IRIS_USER_AGENT,
    IrisAllowanceOutcome, IrisAttestationOutcome, IrisAttestationRequest,
    IrisAttestationResultClass, IrisAttestationTask, IrisConfig, IrisDiagnostic,
    IrisFailureCategory, IrisFeeOutcome, IrisFeeSchedule, IrisHttpRequest, IrisHttpResponse,
    IrisHttpTransport, IrisTransportError, ProofOutcome, cctp_message_flow, cctp_quote_flow,
    iris_attestation_flow,
};
