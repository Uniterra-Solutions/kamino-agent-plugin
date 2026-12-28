//! Abstract task declarations and write authority.
//!
//! The Host is the only actor that owns shared-setting write authority. Task
//! declarations state their input/output types and authority; binding tasks
//! only hand back a [`ConditionalWriteProposal`] and the conditional store task
//! is the sole task marked [`WriteAuthority::HostExclusiveSharedWrite`]. The v2
//! position preview record lives in its own namespace and is written only by
//! [`PreviewStoreTask`] under [`WriteAuthority::HostExclusivePreviewWrite`].
//! Durable bridge transfer records and single-step bridge previews live in two
//! further separate namespaces and are written only by [`BridgeRecordTask`]
//! under [`WriteAuthority::HostExclusiveBridgeRecordWrite`] and
//! [`BridgePreviewTask`] under
//! [`WriteAuthority::HostExclusiveBridgePreviewWrite`].
//! Exact-message signing and frozen-transaction broadcast remain separate
//! authorities from every host-exclusive store write; the legacy v1 tasks use
//! [`SignMessageTask`] and [`SubmitTransactionTask`], while the bridge tasks use
//! [`BridgeSignerCapabilityTask`] and [`BridgeSubmitTask`] with the same
//! abstract signing and broadcast authority classes.
//!
//! Pure data and result shapes live in `uniclaviger-data`; this module keeps
//! only the task declarations that describe how work is dispatched.

use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::*;
use uniclaviger_data::oracle::*;
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::*;
use uniclaviger_data::signer::{
    SignMessageRequest, SignMessageRequestV2, SignedMessage, SignedMessageV2, SignerRequestV2,
    SignerResponseV2,
};
use uniclaviger_data::write::*;
use uniclaviger_kernel::data;

data! {
    /// Who may perform a task's write side effect.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WriteAuthority {
        /// Reads settings or injects pure values only.
        ReadOnly,
        /// Returns a conditional proposal; never writes settings itself.
        ProposeConditionalWrite,
        /// Host-owned, cross-process locked conditional store with revision check.
        HostExclusiveSharedWrite,
        /// Host-only v2 position preview record store with revision-checked CAS.
        /// It never uses the binding load shape or its namespace.
        HostExclusivePreviewWrite,
        /// Host-only durable bridge transfer record store in the dedicated
        /// `bridge-transfers/v1` namespace with revision-checked CAS.
        HostExclusiveBridgeRecordWrite,
        /// Host-only single-step bridge preview record store in the dedicated
        /// `bridge-previews/v1` namespace with revision-checked CAS.
        HostExclusiveBridgePreviewWrite,
        /// Signs one exact unsigned message digest through the Signer Host
        /// OpenSSL provider task only.
        SignExactDigest,
        /// Broadcasts one frozen signed transaction through the tx-submit
        /// plugin only; never a local settings write.
        ExternalTransactionBroadcast,
    }
}

data! {
    /// Stable task identifiers used by table-driven host wiring.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TaskKind {
        ValidateAddress,
        ReadBinding,
        ConfirmRebind,
        StoreBinding,
        CreateQueryTarget,
        CollectPortfolio,
        CollectKlend,
        CollectMetrics,
        /// Read-only generic JSON-RPC exchange.
        CallRpc,
        ReconcilePositions,
        SealReport,
        ProjectOutput,
        BindingTask,
        QueryTask,
        ValidateWriteIntent,
        ConfirmWriteIntent,
        DiscoverKlendObligations,
        ReadObligationTarget,
        PlanKlendObligationInit,
        PlanKlendDepositCollateral,
        PlanKlendWithdrawCollateral,
        CompileTransaction,
        SimulateTransaction,
        SignMessage,
        SubmitTransaction,
        CheckSignatureStatus,
        ProjectWriteOutput,
        /// Full v2 position scan and consistent account batch through one endpoint.
        ReadPositionSnapshot,
        /// Single final getMultipleAccounts batch over retained scan evidence.
        ReadPositionBatch,
        /// Describes whether a snapshot needs external oracle decoding.
        DescribePositionOracles,
        /// Decodes one round of Scope prices without network, clock or KLend rules.
        DecodeScopePrices,
        /// Plans one v2 position action from a request and verified snapshot.
        PlanPosition,
        /// Compiles one v2 position plan into an unsigned message and digest.
        CompilePositionPlan,
        /// Simulates one exact v2 unsigned position message.
        SimulatePositionTransaction,
        /// Quotes the network fee for one exact v2 unsigned message.
        QuotePositionFee,
        /// Quotes rent exemption for one requested account byte size.
        QuotePositionRent,
        /// Reads the current block height for expiry checks.
        ReadPositionBlockHeight,
        /// Host-exclusive v2 preview record create/load/CAS store task.
        PreviewStore,
        /// Validates a preview record and binds its confirmation digest.
        ConfirmPositionIntent,
        /// Prepares one exact signer request without signing it.
        PrepareSignRequest,
        /// Classifies one v2 position transaction signature status.
        CheckPositionSignatureStatus,
        /// Projects one v2 position report into text or JSON output.
        ProjectPositionOutput,
        /// Bridge route, amount, recipient and fee precheck plus quote.
        BridgePrecheckQuote,
        /// Bridge approval step simulation and execution.
        BridgeApprove,
        /// Bridge burn step simulation and execution.
        BridgeBurn,
        /// Bridge attestation lookup and transfer status read.
        BridgeAttestStatus,
        /// Bridge transfer resume and explicit reattestation request.
        BridgeResume,
        /// Bridge destination receive step simulation and execution.
        BridgeReceive,
        /// Capability-bound bridge signer identity and exact-digest signing.
        BridgeSignerCapability,
        /// Controlled one-time event-account capability management and exact
        /// burn-transaction digest signing.
        BridgeEventAccountCapability,
        /// Broadcasts one frozen signed bridge transaction.
        BridgeSubmit,
        /// Host-exclusive durable bridge transfer record store task.
        BridgeRecord,
        /// Host-exclusive single-step bridge preview record store task.
        BridgePreview,
    }
}

/// Runtime declaration passed to the host by value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskDescriptor {
    pub kind: TaskKind,
    pub input_type: &'static str,
    pub output_type: &'static str,
    pub authority: WriteAuthority,
}

/// Compile-time contract for one abstract task.
pub trait TaskContract {
    type Input;
    type Output;
    const KIND: TaskKind;
    const AUTHORITY: WriteAuthority;

    fn descriptor() -> TaskDescriptor {
        TaskDescriptor {
            kind: Self::KIND,
            input_type: std::any::type_name::<Self::Input>(),
            output_type: std::any::type_name::<Self::Output>(),
            authority: Self::AUTHORITY,
        }
    }
}

/// Raw address input must be validated before display; invalid or sensitive
/// input is refused with a fixed reason that never repeats the input.
pub struct ValidateAddressTask;
impl TaskContract for ValidateAddressTask {
    type Input = AddressCandidate;
    type Output = ProcessResult<WalletAddress>;
    const KIND: TaskKind = TaskKind::ValidateAddress;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reads the single binding or reports a setting error; never writes.
pub struct ReadBindingTask;
impl TaskContract for ReadBindingTask {
    type Input = Scope;
    type Output = ProcessResult<Binding>;
    const KIND: TaskKind = TaskKind::ReadBinding;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Asks for explicit confirmation of old/new addresses before a rebind.
pub struct ConfirmRebindTask;
impl TaskContract for ConfirmRebindTask {
    type Input = RebindConfirmation;
    type Output = ProcessResult<ConfirmationOutcome>;
    const KIND: TaskKind = TaskKind::ConfirmRebind;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// The only task allowed to write/delete local binding settings; Host injects
/// the exclusive shared write authority and store plugin performs the locked
/// conditional replacement under the revision guard.
pub struct StoreBindingTask;
impl TaskContract for StoreBindingTask {
    type Input = ConditionalWriteProposal;
    type Output = StoreWriteResult;
    const KIND: TaskKind = TaskKind::StoreBinding;
    const AUTHORITY: WriteAuthority = WriteAuthority::HostExclusiveSharedWrite;
}

/// Freezes the verified binding into an immutable query target.
pub struct CreateQueryTargetTask;
impl TaskContract for CreateQueryTargetTask {
    type Input = QueryTargetRequest;
    type Output = ProcessResult<QueryTarget>;
    const KIND: TaskKind = TaskKind::CreateQueryTarget;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Portfolio plugin read returning product records and sync evidence.
pub struct CollectPortfolioTask;
impl TaskContract for CollectPortfolioTask {
    type Input = PortfolioReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectPortfolio;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// KLend plugin read returning account facts, reserve conversions and gaps.
pub struct CollectKlendTask;
impl TaskContract for CollectKlendTask {
    type Input = KlendReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectKlend;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Metrics plugin read returning field facts and quality.
pub struct CollectMetricsTask;
impl TaskContract for CollectMetricsTask {
    type Input = MetricsReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectMetrics;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reconciles attributed equity keys, field catalog and evidence.
pub struct ReconcilePositionsTask;
impl TaskContract for ReconcilePositionsTask {
    type Input = Dataset;
    type Output = ProcessResult<ReconciledPositions>;
    const KIND: TaskKind = TaskKind::ReconcilePositions;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Seals the single report once from evidence.
pub struct SealReportTask;
impl TaskContract for SealReportTask {
    type Input = SealRequest;
    type Output = ProcessResult<Report>;
    const KIND: TaskKind = TaskKind::SealReport;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Projects one report into text or one parseable JSON document.
pub struct ProjectOutputTask;
impl TaskContract for ProjectOutputTask {
    type Input = OutputRequest;
    type Output = ProcessResult<RenderedOutput>;
    const KIND: TaskKind = TaskKind::ProjectOutput;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Validates one write intent before any chain read or signer access.
pub struct ValidateWriteIntentTask;
impl TaskContract for ValidateWriteIntentTask {
    type Input = WriteIntent;
    type Output = ProcessResult<Preview>;
    const KIND: TaskKind = TaskKind::ValidateWriteIntent;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Binds a previewed write intent to its explicit confirmation digest.
pub struct ConfirmWriteIntentTask;
impl TaskContract for ConfirmWriteIntentTask {
    type Input = Preview;
    type Output = ProcessResult<ConfirmationDigest>;
    const KIND: TaskKind = TaskKind::ConfirmWriteIntent;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Performs the complete wallet-owned obligation scan for a target market.
pub struct DiscoverKlendObligationsTask;
impl TaskContract for DiscoverKlendObligationsTask {
    type Input = WriteIntent;
    type Output = ProcessResult<ObligationResolution>;
    const KIND: TaskKind = TaskKind::DiscoverKlendObligations;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reads and verifies the obligation/reserve target snapshot.
pub struct ReadObligationTargetTask;
impl TaskContract for ReadObligationTargetTask {
    type Input = WriteIntent;
    type Output = ProcessResult<ObligationSnapshot>;
    const KIND: TaskKind = TaskKind::ReadObligationTarget;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Plans the Vanilla obligation and optional user-metadata initialization.
pub struct PlanKlendObligationInitTask;
impl TaskContract for PlanKlendObligationInitTask {
    type Input = WriteIntent;
    type Output = ProcessResult<TransactionPlan>;
    const KIND: TaskKind = TaskKind::PlanKlendObligationInit;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Plans the canonical KLend deposit-collateral transaction.
pub struct PlanKlendDepositCollateralTask;
impl TaskContract for PlanKlendDepositCollateralTask {
    type Input = WriteIntent;
    type Output = ProcessResult<TransactionPlan>;
    const KIND: TaskKind = TaskKind::PlanKlendDepositCollateral;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Plans the canonical KLend withdraw-collateral transaction.
pub struct PlanKlendWithdrawCollateralTask;
impl TaskContract for PlanKlendWithdrawCollateralTask {
    type Input = WriteIntent;
    type Output = ProcessResult<TransactionPlan>;
    const KIND: TaskKind = TaskKind::PlanKlendWithdrawCollateral;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Compiles a canonical plan into unsigned message bytes.
pub struct CompileTransactionTask;
impl TaskContract for CompileTransactionTask {
    type Input = TransactionPlan;
    type Output = ProcessResult<UnsignedMessage>;
    const KIND: TaskKind = TaskKind::CompileTransaction;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Simulates the exact unsigned message before any signature request.
pub struct SimulateTransactionTask;
impl TaskContract for SimulateTransactionTask {
    type Input = UnsignedMessage;
    type Output = ProcessResult<SimulationOutcome>;
    const KIND: TaskKind = TaskKind::SimulateTransaction;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Signs one exact unsigned message through the Signer Host.
pub struct SignMessageTask;
impl TaskContract for SignMessageTask {
    type Input = SignMessageRequest;
    type Output = ProcessResult<SignedMessage>;
    const KIND: TaskKind = TaskKind::SignMessage;
    const AUTHORITY: WriteAuthority = WriteAuthority::SignExactDigest;
}

/// Broadcasts one frozen signed transaction through tx-submit.
pub struct SubmitTransactionTask;
impl TaskContract for SubmitTransactionTask {
    type Input = SignedTransaction;
    type Output = ProcessResult<SignatureBytes>;
    const KIND: TaskKind = TaskKind::SubmitTransaction;
    const AUTHORITY: WriteAuthority = WriteAuthority::ExternalTransactionBroadcast;
}

/// Checks signature status without re-signing or rebuilding bytes.
pub struct CheckSignatureStatusTask;
impl TaskContract for CheckSignatureStatusTask {
    type Input = SignatureBytes;
    type Output = ProcessResult<WriteStatus>;
    const KIND: TaskKind = TaskKind::CheckSignatureStatus;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Projects the single write report into text or JSON output.
pub struct ProjectWriteOutputTask;
impl TaskContract for ProjectWriteOutputTask {
    type Input = WriteReport;
    type Output = ProcessResult<RenderedOutput>;
    const KIND: TaskKind = TaskKind::ProjectWriteOutput;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Performs the complete v2 position scan and returns one complete,
/// slot-bounded snapshot from the single selected endpoint. The input carries
/// the bound request plus the caller floor; endpoint, clock and transport come
/// from the injected execution context.
pub struct ReadPositionSnapshotTask;
impl TaskContract for ReadPositionSnapshotTask {
    type Input = PositionReadInput;
    type Output = PositionTaskResult<PositionSnapshot>;
    const KIND: TaskKind = TaskKind::ReadPositionSnapshot;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Performs only the single final getMultipleAccounts batch, retaining the
/// original scan evidence S and computed floor F.
pub struct ReadPositionBatchTask;
impl TaskContract for ReadPositionBatchTask {
    type Input = PositionBatchInput;
    type Output = PositionTaskResult<ObservedBatch>;
    const KIND: TaskKind = TaskKind::ReadPositionBatch;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Describes whether a snapshot needs an external oracle decode round.
pub struct DescribePositionOraclesTask;
impl TaskContract for DescribePositionOraclesTask {
    type Input = (PositionRequest, PositionSnapshot);
    type Output = PositionTaskResult<OracleWork>;
    const KIND: TaskKind = TaskKind::DescribePositionOracles;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Decodes one round of Scope prices through the Scope plugin task machine.
pub struct DecodeScopePricesTask;
impl TaskContract for DecodeScopePricesTask {
    type Input = OracleDecodeInput;
    type Output = OracleDecodeAnswer;
    const KIND: TaskKind = TaskKind::DecodeScopePrices;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Single v2 position planner for all four actions; it accepts the request,
/// the same snapshot and explicit oracle evidence, and returns the plan with
/// its per-round usage ceiling.
pub struct PositionPlannerTask;
impl TaskContract for PositionPlannerTask {
    type Input = PositionPlanningInput;
    type Output = PositionTaskResult<PlannedPosition>;
    const KIND: TaskKind = TaskKind::PlanPosition;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Compiles one v2 position plan with a fresh blockhash into an unsigned
/// message and its digest inside the shared compile core.
pub struct CompilePositionPlanTask;
impl TaskContract for CompilePositionPlanTask {
    type Input = (PositionPlan, String);
    type Output = ProcessResult<PositionExecution>;
    const KIND: TaskKind = TaskKind::CompilePositionPlan;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Simulates one exact v2 unsigned position message at or above the supplied
/// minimum context slot and returns the receipt bound to its digest, slot,
/// outcome and required account diffs.
pub struct SimulatePositionTransactionTask;
impl TaskContract for SimulatePositionTransactionTask {
    type Input = (UnsignedMessage, Slot);
    type Output = PositionTaskResult<SimulationReceipt>;
    const KIND: TaskKind = TaskKind::SimulatePositionTransaction;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Quotes the network fee for one exact v2 unsigned position message.
pub struct QuotePositionFeeTask;
impl TaskContract for QuotePositionFeeTask {
    type Input = UnsignedMessage;
    type Output = ProcessResult<u64>;
    const KIND: TaskKind = TaskKind::QuotePositionFee;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Quotes rent exemption for one account byte size.
pub struct QuotePositionRentTask;
impl TaskContract for QuotePositionRentTask {
    type Input = u64;
    type Output = ProcessResult<u64>;
    const KIND: TaskKind = TaskKind::QuotePositionRent;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reads the current block height through the selected endpoint.
pub struct ReadPositionBlockHeightTask;
impl TaskContract for ReadPositionBlockHeightTask {
    type Input = Scope;
    type Output = ProcessResult<u64>;
    const KIND: TaskKind = TaskKind::ReadPositionBlockHeight;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// The only task allowed to write v2 preview records in the dedicated
/// position-preview namespace. The Host injects the exclusive preview write
/// authority and the preview store performs create/load/claim/signature/outcome
/// CAS with the Host-observed timestamp and expected revision.
pub struct PreviewStoreTask;
impl TaskContract for PreviewStoreTask {
    type Input = (PreviewRecord, Revision, Timestamp);
    type Output = ProcessResult<PreviewRecord>;
    const KIND: TaskKind = TaskKind::PreviewStore;
    const AUTHORITY: WriteAuthority = WriteAuthority::HostExclusivePreviewWrite;
}

/// Validates one frozen preview record and re-derives its confirmation digest.
pub struct ConfirmPositionIntentTask;
impl TaskContract for ConfirmPositionIntentTask {
    type Input = PreviewRecord;
    type Output = ProcessResult<ConfirmationDigest>;
    const KIND: TaskKind = TaskKind::ConfirmPositionIntent;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Prepares one exact signer request from the final simulated unsigned message,
/// request id and public context. It never contacts the signer or signs.
pub struct PrepareSignRequestTask;
impl TaskContract for PrepareSignRequestTask {
    type Input = (UnsignedMessage, RequestId, String);
    type Output = ProcessResult<SignMessageRequest>;
    const KIND: TaskKind = TaskKind::PrepareSignRequest;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Classifies one v2 position transaction signature status without
/// re-signing, rebuilding or broadcasting bytes.
pub struct CheckPositionSignatureStatusTask;
impl TaskContract for CheckPositionSignatureStatusTask {
    type Input = SignatureBytes;
    type Output = ProcessResult<PositionStatus>;
    const KIND: TaskKind = TaskKind::CheckPositionSignatureStatus;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Projects the single v2 position report into text or JSON output.
pub struct ProjectPositionOutputTask;
impl TaskContract for ProjectPositionOutputTask {
    type Input = PositionReport;
    type Output = ProcessResult<RenderedOutput>;
    const KIND: TaskKind = TaskKind::ProjectPositionOutput;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Prechecks a bridge route, amount, payer, recipient and mode, then produces
/// its quote without planning or submitting any chain step.
pub struct BridgePrecheckQuoteTask;
impl TaskContract for BridgePrecheckQuoteTask {
    type Input = (
        BridgeRoute,
        UsdcAmount,
        BridgeMode,
        ChainAccountAddress,
        BridgeRecipient,
    );
    type Output = ProcessResult<BridgeQuote>;
    const KIND: TaskKind = TaskKind::BridgePrecheckQuote;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Runs the bridge approval step from a checked transfer record and returns the
/// single sealed step report; simulation is the default and submission requires
/// the separate preview, signing and broadcast tasks.
pub struct BridgeApproveTask;
impl TaskContract for BridgeApproveTask {
    type Input = BridgeTransferRecord;
    type Output = ProcessResult<BridgeReport>;
    const KIND: TaskKind = TaskKind::BridgeApprove;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Runs the bridge burn step from a checked transfer record and returns the
/// single sealed step report; simulation is the default and submission requires
/// the separate preview, signing and broadcast tasks.
pub struct BridgeBurnTask;
impl TaskContract for BridgeBurnTask {
    type Input = BridgeTransferRecord;
    type Output = ProcessResult<BridgeReport>;
    const KIND: TaskKind = TaskKind::BridgeBurn;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reads bridge attestation facts and transfer status for one transfer without
/// signing, submitting or mutating any record.
pub struct BridgeAttestStatusTask;
impl TaskContract for BridgeAttestStatusTask {
    type Input = BridgeTransferId;
    type Output = ProcessResult<BridgeReport>;
    const KIND: TaskKind = TaskKind::BridgeAttestStatus;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Resumes one recorded transfer from durable facts and may request a fresh
/// attestation; it never authorizes or creates a new burn.
pub struct BridgeResumeTask;
impl TaskContract for BridgeResumeTask {
    type Input = BridgeTransferId;
    type Output = ProcessResult<BridgeReport>;
    const KIND: TaskKind = TaskKind::BridgeResume;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Runs the bridge destination receive step from the checked transfer record
/// and verified attestation fact and returns the single sealed step report;
/// simulation is the default and submission requires the separate preview,
/// signing and broadcast tasks.
pub struct BridgeReceiveTask;
impl TaskContract for BridgeReceiveTask {
    type Input = (BridgeTransferRecord, IrisAttestation);
    type Output = ProcessResult<BridgeReport>;
    const KIND: TaskKind = TaskKind::BridgeReceive;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Verifies one capability-bound bridge signer identity and signs one exact
/// v2 signer request digest; wrong scheme, chain, slot, capability or expected
/// public identity is refused by the signer boundary.
pub struct BridgeSignerCapabilityTask;
impl TaskContract for BridgeSignerCapabilityTask {
    type Input = SignMessageRequestV2;
    type Output = ProcessResult<SignedMessageV2>;
    const KIND: TaskKind = TaskKind::BridgeSignerCapability;
    const AUTHORITY: WriteAuthority = WriteAuthority::SignExactDigest;
}

/// Manages one controlled one-time event-account capability (allocation,
/// exact burn-transaction digest signing and retirement) through the signer
/// protocol. It is not an unlockable slot and never declares a store write.
pub struct BridgeEventAccountCapabilityTask;
impl TaskContract for BridgeEventAccountCapabilityTask {
    type Input = SignerRequestV2;
    type Output = ProcessResult<SignerResponseV2>;
    const KIND: TaskKind = TaskKind::BridgeEventAccountCapability;
    const AUTHORITY: WriteAuthority = WriteAuthority::SignExactDigest;
}

/// Broadcasts one frozen signed bridge transaction envelope and returns its
/// public transaction identity; it never signs or rebuilds bytes.
pub struct BridgeSubmitTask;
impl TaskContract for BridgeSubmitTask {
    type Input = FrozenSignedBytes;
    type Output = ProcessResult<BridgeTransactionIdentity>;
    const KIND: TaskKind = TaskKind::BridgeSubmit;
    const AUTHORITY: WriteAuthority = WriteAuthority::ExternalTransactionBroadcast;
}

/// The only task allowed to write durable bridge transfer records in the
/// dedicated `bridge-transfers/v1` namespace. The Host injects the exclusive
/// record write authority and the store task performs create/update/CAS with
/// the Host-observed timestamp and expected revision.
pub struct BridgeRecordTask;
impl TaskContract for BridgeRecordTask {
    type Input = (BridgeTransferRecord, Revision, Timestamp);
    type Output = ProcessResult<BridgeTransferRecord>;
    const KIND: TaskKind = TaskKind::BridgeRecord;
    const AUTHORITY: WriteAuthority = WriteAuthority::HostExclusiveBridgeRecordWrite;
}

/// The only task allowed to write single-step bridge previews in the dedicated
/// `bridge-previews/v1` namespace. The Host injects the exclusive preview write
/// authority and the store task performs create/load/claim/signature/outcome
/// CAS with the Host-observed timestamp and expected revision.
pub struct BridgePreviewTask;
impl TaskContract for BridgePreviewTask {
    type Input = (BridgePreviewRecord, Revision, Timestamp);
    type Output = ProcessResult<BridgePreviewRecord>;
    const KIND: TaskKind = TaskKind::BridgePreview;
    const AUTHORITY: WriteAuthority = WriteAuthority::HostExclusiveBridgePreviewWrite;
}

/// Phantom marker helper for downstream table-driven hosts that need to name
/// the pair of input/output types without instantiating a task.
pub struct TaskSignature<I, O>(PhantomData<fn(I) -> O>);

impl<I, O> TaskSignature<I, O> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<I, O> Default for TaskSignature<I, O> {
    fn default() -> Self {
        Self::new()
    }
}
