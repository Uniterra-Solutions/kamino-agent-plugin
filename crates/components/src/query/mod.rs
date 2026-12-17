//! Query task: acquire a frozen target, collect evidence, map equity keys,
//! supplement required fields and seal exactly one report.
//!
//! The shared boundary declarations live in `kamino-agent-data`,
//! `kamino-agent-kernel` and `crate::contracts`. This module owns only the query task stages and the
//! coverage reduction. It performs no I/O and reads no hidden clock: the Host
//! injects the binding read result, evidence replies, cancellation and time
//! values.

pub mod seal;
mod session;

pub use seal::{
    CoverageAssessment, assess_dataset, may_claim_no_positions, requires_retry, seal_dataset,
};
pub(crate) use seal::{issue_for_evidence_outcome, issue_for_missing_value};
pub use session::{
    QueryDispatch, QueryEdge, QueryPlan, QueryReply, QuerySession, QueryStart, QueryTerminal,
    ReplyDisposition, StartOutcome, start_query,
};

kamino_agent_kernel::machine! {
    /// Query task stages from target acquisition to sealing.
    pub query_flow {
        initial: AcquireTarget;
        states { AcquireTarget, Collect, MapEquity, FillFields, Seal }
        terminal {
            Unbound, SettingError, ErrorReport, PartialReport, CompleteReport,
            Cancelled
        }
        events {
            UnboundFound, ReadFailed, TargetFrozen, NoUsableFacts, FactsAvailable,
            NeedsFields, NoMoreFields, FieldsResolved, SealedComplete, SealedPartial,
            SealedError, Cancelled
        }
        open { AcquireTarget, Collect, MapEquity, FillFields, Seal }
        transitions {
            AcquireTarget {
                UnboundFound => Unbound,
                ReadFailed => SettingError,
                TargetFrozen => Collect,
            }
            Collect {
                NoUsableFacts => ErrorReport,
                FactsAvailable => MapEquity,
                Cancelled => Cancelled,
            }
            MapEquity {
                NeedsFields => FillFields,
                NoMoreFields => Seal,
            }
            FillFields {
                FieldsResolved => Seal,
                Cancelled => Cancelled,
            }
            Seal {
                SealedComplete => CompleteReport,
                SealedPartial => PartialReport,
                SealedError => ErrorReport,
            }
        }
    }
}
