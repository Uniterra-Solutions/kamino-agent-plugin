//! Query task: freeze the query target, collect evidence, map equity keys,
//! supplement required fields and seal exactly one report through SealReport.
//!
//! The shared boundary declarations live in `uniclaviger-data`,
//! `uniclaviger-kernel` and `crate::contracts`. This module owns only the target
//! freeze judgement, the SealReport operation and the query task stages. It
//! performs no I/O and reads no hidden clock: the Host injects the binding read
//! result, evidence replies, cancellation and time values.

mod seal;
mod session;

pub(crate) use seal::SealErrorStart;
pub use seal::{
    SealReportInput, SealReportOutcome, SealReportSession, SealReportStart, seal_report_flow,
};
pub use session::{
    AccountEvidenceRequirement, FieldSupplementGroup, FieldSupplementRequirement,
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryDispatch,
    QueryPlan, QueryReply, QueryStart, ReplyKind, RequiredField, SectionKind, SectionRequirement,
};
pub(crate) use session::{
    QuerySession, QueryTerminal, ReplyDisposition, StartOutcome, start_query,
};

uniclaviger_kernel::machine! {
    /// FreezeTarget operation machine: Requested + Start runs the private
    /// target judgement and answers Target, Unbound or SettingError. Every
    /// other cell is an explicit reject returning `None` with no self-loop.
    pub freeze_target_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal { Target, Unbound, SettingError }
        events { Start, TargetFrozen, UnboundFound, ReadFailed }
        open {}
        transitions {
            Requested {
                Start => Classifying,
            }
            Classifying {
                TargetFrozen => Target,
                UnboundFound => Unbound,
                ReadFailed => SettingError,
            }
        }
        reject {
            Requested { TargetFrozen, UnboundFound, ReadFailed }
            Classifying { Start }
        }
    }
}

uniclaviger_kernel::machine! {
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
        open {}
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
        reject {
            AcquireTarget {
                NoUsableFacts, FactsAvailable, NeedsFields, NoMoreFields, FieldsResolved,
                SealedComplete, SealedPartial, SealedError, Cancelled
            }
            Collect {
                UnboundFound, ReadFailed, TargetFrozen, NeedsFields, NoMoreFields,
                FieldsResolved, SealedComplete, SealedPartial, SealedError
            }
            MapEquity {
                UnboundFound, ReadFailed, TargetFrozen, NoUsableFacts, FactsAvailable,
                FieldsResolved, SealedComplete, SealedPartial, SealedError, Cancelled
            }
            FillFields {
                UnboundFound, ReadFailed, TargetFrozen, NoUsableFacts, FactsAvailable,
                NeedsFields, NoMoreFields, SealedComplete, SealedPartial, SealedError
            }
            Seal {
                UnboundFound, ReadFailed, TargetFrozen, NoUsableFacts, FactsAvailable,
                NeedsFields, NoMoreFields, FieldsResolved, Cancelled
            }
        }
    }
}
