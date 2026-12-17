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

use crate::binding_task::{BindingTaskInput, BindingTaskOutcome};
use crate::query_task::{QueryTaskInput, QueryTaskOutcome};
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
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
        ReconcilePositions,
        SealReport,
        ProjectOutput,
        BindingTask,
        QueryTask,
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

/// Component binding task machine invoked by the Host by value. The Host
/// passes declared inputs and receives only the component outcome class; all
/// binding decisions, proposal checks and report mapping stay in the component
/// table.
pub struct BindingTask;
impl TaskContract for BindingTask {
    type Input = BindingTaskInput;
    type Output = BindingTaskOutcome;
    const KIND: TaskKind = TaskKind::BindingTask;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Component query task machine invoked by the Host by value. Target freezing,
/// reply correlation, sealing and error reports stay in the component table.
pub struct QueryTask;
impl TaskContract for QueryTask {
    type Input = QueryTaskInput;
    type Output = QueryTaskOutcome;
    const KIND: TaskKind = TaskKind::QueryTask;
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
