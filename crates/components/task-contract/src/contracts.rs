//! Abstract task declarations and write authority.
//!
//! The Host is the only actor that owns shared-setting write authority. Task
//! declarations state their input/output types and authority; binding tasks
//! only hand back a [`ConditionalWriteProposal`] and the conditional store task
//! is the sole task marked [`WriteAuthority::HostExclusiveSharedWrite`].
//!
//! Pure data and result shapes live in `kamino-agent-data`; this module keeps
//! only the task declarations that describe how work is dispatched.

use std::marker::PhantomData;

use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::{SignMessageRequest, SignedMessage};
use kamino_agent_data::write::*;
use kamino_agent_kernel::data;
use serde::{Deserialize, Serialize};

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
