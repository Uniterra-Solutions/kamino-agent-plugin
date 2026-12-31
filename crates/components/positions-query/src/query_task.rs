//! Host-facing query task session, FreezeTarget operation machine and
//! SealReport operation machine.
//!
//! FreezeTarget owns the single target judgement; SealReport owns the single
//! completeness, empty-scope, gap, stable-ordering, InvalidEvidence and error
//! report sealing judgement; the query task machine consumes those typed
//! answers and owns dispatch draining and reply correlation. The Host only
//! sends listed inputs (start, next, accept reply/reconciled/sealed, cancel,
//! reject dispatch, observe intruder) and looks up its own host table from the
//! returned [`QueryTaskOutcome`] class.

use std::collections::VecDeque;

pub use crate::query::{
    AccountEvidenceRequirement, FieldSupplementGroup, FieldSupplementRequirement,
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryDispatch,
    QueryPlan, QueryReply, QueryStart, ReplyKind, RequiredField, SealReportInput,
    SealReportOutcome, SealReportSession, SealReportStart, SectionKind, SectionRequirement,
    freeze_target_flow, query_flow, seal_report_flow,
};
use crate::query::{
    QuerySession, QueryTerminal, ReplyDisposition, SealErrorStart, StartOutcome, start_query,
};
use uniclaviger_component_task_contract::contracts::{TaskContract, TaskKind, WriteAuthority};
use uniclaviger_data::contracts::AttributedDataset;
use uniclaviger_data::shapes::*;

/// One declared input event handed to the query task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryTaskInput {
    Start { start: QueryStart, plan: QueryPlan },
    Next,
    AcceptReply(QueryReply),
    AcceptReconciled(AttributedDataset),
    AcceptSealed(SealReportOutcome),
    Cancel,
    RejectDispatch(SafeError),
    ObserveIntruder(QueryReply),
}

/// Final query report plus contract errors that the Host records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTaskReport {
    pub report: Report,
    pub contract_errors: Vec<SafeError>,
}

/// Declared outcome class returned to the Host after each input.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum QueryTaskOutcome {
    Started,
    DispatchRequired(QueryDispatch),
    ReplyAccepted,
    ReportReady(QueryTaskReport),
    Cancelled { contract_errors: Vec<SafeError> },
    IntruderIgnored(SafeError),
}

/// Stateful query task machine owned by the component layer.
#[derive(Debug, Clone)]
pub struct QueryTaskSession {
    session: Option<QuerySession>,
    scope: Option<Scope>,
    observed_at: Timestamp,
    page_version: PageVersion,
    pending: VecDeque<QueryDispatch>,
}

impl Default for QueryTaskSession {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryTaskSession {
    pub fn new() -> Self {
        Self {
            session: None,
            scope: None,
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            pending: VecDeque::new(),
        }
    }

    /// Advance the query task with one declared input and return its outcome.
    pub fn advance(&mut self, input: QueryTaskInput) -> QueryTaskOutcome {
        match input {
            QueryTaskInput::Start { start, plan } => self.start(start, plan),
            QueryTaskInput::Next => self.next(),
            QueryTaskInput::AcceptReply(reply) => self.accept_reply(reply),
            QueryTaskInput::AcceptReconciled(attributed) => self.accept_reconciled(attributed),
            QueryTaskInput::AcceptSealed(outcome) => self.accept_sealed(outcome),
            QueryTaskInput::Cancel => self.cancel(),
            QueryTaskInput::RejectDispatch(error) => self.reject_dispatch(error),
            QueryTaskInput::ObserveIntruder(reply) => {
                QueryTaskOutcome::IntruderIgnored(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    intruder_message(reply.kind),
                ))
            }
        }
    }

    fn start(&mut self, start: QueryStart, plan: QueryPlan) -> QueryTaskOutcome {
        self.session = None;
        self.pending.clear();
        self.scope = Some(start.scope.clone());
        self.observed_at = start.read_started_at;
        self.page_version = start.page_version.clone();
        let binding_for_report = match &start.target_result {
            FreezeTargetOutcome::Target(target) => {
                Binding::bound(target.binding_revision, target.wallet.clone())
            }
            FreezeTargetOutcome::Unbound(binding) => binding.clone(),
            FreezeTargetOutcome::SettingError(_) | FreezeTargetOutcome::Failed(_) => {
                Binding::unbound(Revision::INITIAL)
            }
        };
        match start_query(start, plan) {
            StartOutcome::Unbound(error) => {
                let report = self.error_report(
                    binding_for_report,
                    None,
                    &error,
                    "bind a public address first",
                );
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors: Vec::new(),
                })
            }
            StartOutcome::SettingError(error) => {
                let report = self.error_report(
                    Binding::unbound(Revision::INITIAL),
                    None,
                    &error,
                    "verify the local binding setting and retry",
                );
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors: Vec::new(),
                })
            }
            StartOutcome::Failed(error) => {
                let report = self.error_report(
                    binding_for_report,
                    None,
                    &error,
                    "discard the mismatched task result and retry",
                );
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors: vec![error],
                })
            }
            StartOutcome::Started(mut session) => {
                self.pending = session.take_dispatches().into();
                self.session = Some(*session);
                QueryTaskOutcome::Started
            }
        }
    }

    fn next(&mut self) -> QueryTaskOutcome {
        if let Some(dispatch) = self.pending.pop_front() {
            return QueryTaskOutcome::DispatchRequired(dispatch);
        }
        let Some(session) = self.session.as_ref() else {
            let error = contract_violation("query task has not started");
            let report = self.error_report(
                Binding::unbound(Revision::INITIAL),
                None,
                &error,
                "discard the mismatched task result and retry",
            );
            return QueryTaskOutcome::ReportReady(QueryTaskReport {
                report,
                contract_errors: vec![error],
            });
        };
        if let Some(terminal) = session.terminal().cloned() {
            let session_errors = session.contract_errors().to_vec();
            return match terminal {
                QueryTerminal::Complete(report)
                | QueryTerminal::Partial(report)
                | QueryTerminal::Error(report) => QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors: session_errors,
                }),
                QueryTerminal::Cancelled => QueryTaskOutcome::Cancelled {
                    contract_errors: session_errors,
                },
            };
        }
        let error = contract_violation("query task has no pending dispatch and no terminal report");
        let target = session.target().clone();
        let binding = Binding::bound(target.binding_revision, target.wallet.clone());
        let session_errors = session.contract_errors().to_vec();
        let report = self.error_report(
            binding,
            Some(target),
            &error,
            "discard the stalled query and retry",
        );
        let mut contract_errors = vec![error];
        contract_errors.extend(session_errors);
        QueryTaskOutcome::ReportReady(QueryTaskReport {
            report,
            contract_errors,
        })
    }

    fn accept_reply(&mut self, reply: QueryReply) -> QueryTaskOutcome {
        let Some(session) = self.session.as_mut() else {
            let error = contract_violation("query reply arrived before the query task started");
            let report = self.error_report(
                Binding::unbound(Revision::INITIAL),
                None,
                &error,
                "discard the mismatched task result and retry",
            );
            return QueryTaskOutcome::ReportReady(QueryTaskReport {
                report,
                contract_errors: vec![error],
            });
        };
        match session.accept_reply(reply) {
            ReplyDisposition::Accepted => {
                let new_dispatches = session.take_dispatches();
                self.pending.extend(new_dispatches);
                QueryTaskOutcome::ReplyAccepted
            }
            ReplyDisposition::RejectedSource(error) => {
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
            _ => {
                let error =
                    contract_violation("query task result did not match the dispatched contract");
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
        }
    }

    fn accept_reconciled(&mut self, attributed: AttributedDataset) -> QueryTaskOutcome {
        let Some(session) = self.session.as_mut() else {
            let error =
                contract_violation("reconcile answer arrived before the query task started");
            let report = self.error_report(
                Binding::unbound(Revision::INITIAL),
                None,
                &error,
                "discard the mismatched task result and retry",
            );
            return QueryTaskOutcome::ReportReady(QueryTaskReport {
                report,
                contract_errors: vec![error],
            });
        };
        match session.accept_reconciled(attributed) {
            ReplyDisposition::Accepted => {
                let new_dispatches = session.take_dispatches();
                self.pending.extend(new_dispatches);
                QueryTaskOutcome::ReplyAccepted
            }
            ReplyDisposition::RejectedSource(error) => {
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
            _ => {
                let error =
                    contract_violation("query task result did not match the dispatched contract");
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
        }
    }

    fn accept_sealed(&mut self, outcome: SealReportOutcome) -> QueryTaskOutcome {
        let Some(session) = self.session.as_mut() else {
            let error = contract_violation("seal answer arrived before the query task started");
            let report = self.error_report(
                Binding::unbound(Revision::INITIAL),
                None,
                &error,
                "discard the mismatched task result and retry",
            );
            return QueryTaskOutcome::ReportReady(QueryTaskReport {
                report,
                contract_errors: vec![error],
            });
        };
        match session.accept_sealed(outcome) {
            ReplyDisposition::Accepted => {
                let new_dispatches = session.take_dispatches();
                self.pending.extend(new_dispatches);
                QueryTaskOutcome::ReplyAccepted
            }
            ReplyDisposition::RejectedSource(error) => {
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
            _ => {
                let error =
                    contract_violation("query task result did not match the dispatched contract");
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let session_errors = session.contract_errors().to_vec();
                let report = self.error_report(
                    binding,
                    Some(target),
                    &error,
                    "discard the mismatched task result and retry",
                );
                let mut contract_errors = vec![error];
                contract_errors.extend(session_errors);
                QueryTaskOutcome::ReportReady(QueryTaskReport {
                    report,
                    contract_errors,
                })
            }
        }
    }

    fn cancel(&mut self) -> QueryTaskOutcome {
        let Some(session) = self.session.as_mut() else {
            return QueryTaskOutcome::Cancelled {
                contract_errors: Vec::new(),
            };
        };
        session.cancel();
        QueryTaskOutcome::Cancelled {
            contract_errors: session.contract_errors().to_vec(),
        }
    }

    fn reject_dispatch(&mut self, error: SafeError) -> QueryTaskOutcome {
        let Some(session) = self.session.as_ref() else {
            let report = self.error_report(
                Binding::unbound(Revision::INITIAL),
                None,
                &error,
                "discard the mismatched task result and retry",
            );
            return QueryTaskOutcome::ReportReady(QueryTaskReport {
                report,
                contract_errors: vec![error],
            });
        };
        let target = session.target().clone();
        let binding = Binding::bound(target.binding_revision, target.wallet.clone());
        let session_errors = session.contract_errors().to_vec();
        let report = self.error_report(
            binding,
            Some(target),
            &error,
            "discard the mismatched task result and retry",
        );
        let mut contract_errors = vec![error];
        contract_errors.extend(session_errors);
        QueryTaskOutcome::ReportReady(QueryTaskReport {
            report,
            contract_errors,
        })
    }

    fn error_report(
        &self,
        binding: Binding,
        target: Option<QueryTarget>,
        error: &SafeError,
        next_step: &str,
    ) -> Report {
        let mut session = SealReportSession::new();
        match session.seal_error(SealErrorStart {
            binding,
            scope: self.scope.clone(),
            target,
            observed_at: self.observed_at,
            page_version: self.page_version.clone(),
            error: error.clone(),
            next_step: next_step.to_string(),
        }) {
            SealReportOutcome::Error(report) => report,
            other => unreachable!("error sealing must answer Error, got {other:?}"),
        }
    }
}

fn intruder_message(kind: ReplyKind) -> &'static str {
    match kind {
        ReplyKind::Sections | ReplyKind::Accounts | ReplyKind::Fields => {
            "external query result arrived outside a Host dispatch and was ignored"
        }
        ReplyKind::Other => "external result type is not a dispatched query task and was ignored",
    }
}

fn contract_violation(message: &str) -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, message.to_string())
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
