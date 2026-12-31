//! CCTP V2 protocol plugin.
//!
//! Owns CCTP V2 protocol constants, protocol fee/rate terms calculation,
//! burn-message decode and binding, proof binding, the closed Iris
//! ResolveEndpoint/ReadFees/ReadFastAllowance/ReadAttestation operations over
//! an injected HTTP transport, and post-submit mode reporting. Standard/Fast mode choice, Fast allowance
//! capacity, quote bounds and unknown-cost outcomes live in the
//! bridge-transfer QuoteTransfer operation; product route permission lives in
//! ListRoutes and amount/fee-bound policy in CheckProtocolAmount. It never
//! builds or signs transactions, never broadcasts, never reads keys and never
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
    BindMessageInput, BindMessageOutcome, BindMessageResultClass, BindMessageTask,
    BurnMessageExpectation, CctpErrorCode, CctpFeeBps, CctpModeInput, CctpModeOutcome,
    CctpModeResult, CctpProtocolTask, CctpQuoteInput, CctpQuoteOutcome, CctpQuoteTask,
    CctpUsdcAllowance, DecodedBurnMessage, IRIS_ACCEPT_HEADER, IRIS_USER_AGENT,
    IrisAllowanceOutcome, IrisAttestationOutcome, IrisAttestationRequest,
    IrisAttestationResultClass, IrisConfig, IrisDiagnostic, IrisFailureCategory, IrisFeeOutcome,
    IrisFeeSchedule, IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError,
    ObservedMessage, ProofOutcome, ReadAttestationTask, ReadFastAllowanceTask, ReadFeesTask,
    ResolveEndpointInput, ResolveEndpointOutcome, ResolveEndpointTask, VerifyProofInput,
    VerifyProofTask, bind_message_flow, cctp_quote_flow, read_attestation_flow,
    read_fast_allowance_flow, read_fees_flow, resolve_endpoint_flow, verify_proof_flow,
};
