//! Declared Host actor state machines.
//!
//! Every advancement decision in the Host is a table lookup in one of these
//! `machine!` declarations. Scheduling/time/retry/backoff states are
//! deliberately absent so bounded exhaustive walkers can enumerate the whole
//! state space. Branch classification in the Host source:
//!
//! * wiring: matching a lower task outcome class to the next declared Host
//!   event, passing values between declared task inputs, and choosing the
//!   action for a Host state;
//! * business rules: none in the Host; the closed owner Bind, View and Unbind
//!   machines, ResolveWallet explicit/read/binding resolution, proposal/consent
//!   checks, conditional-write reread handling, report/issue mapping, query
//!   target freezing, neutral section/field-supplement/account requirement
//!   dispatch, reply correlation/sealing and source validation live in the
//!   component task machines (`binding_task`, `query_task`). The Host holds no
//!   second binding
//!   stage machine, binding outcome adapter, explicit-wallet branch,
//!   target-freezing judgement, unbind decision/Reread branch, unbound/unreadable
//!   branch or field-based reply judgement; it only sends declared inputs (View
//!   sends only the Read permit; Unbind sends its declared Read/Store/Reread
//!   inputs; ResolveWallet sends its Start and the single Read permit;
//!   FreezeTarget sends its Start with the resolved binding answer) and commits
//!   the requested effects;
//! * lifecycle: resource acquisition and reverse-order release are driven by
//!   `host_lifecycle_flow` and the HostLifecycle stack.

uniclaviger_kernel::machine! {
    /// Command routing: one exclusive host command chooses exactly one route.
    pub host_command_flow {
        initial: Received;
        states { Received }
        terminal { BindRoute, ViewRoute, UnbindRoute, QueryRoute }
        events { BindCommand, ViewCommand, UnbindCommand, QueryCommand }
        open {}
        transitions {
            Received {
                BindCommand => BindRoute,
                ViewCommand => ViewRoute,
                UnbindCommand => UnbindRoute,
                QueryCommand => QueryRoute,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Query-task advancement: resolve wallet -> FreezeTarget -> dispatch
    /// collect -> accept replies -> seal -> report, with interruption/cancel
    /// terminating without a report.
    pub host_query_flow {
        initial: ResolveWallet;
        states { ResolveWallet, FreezeTarget, QueryLoop, QueryDispatch }
        terminal { QueryReportReady, QueryCancelled }
        events {
            WalletResolved, TargetFrozen, DispatchRequired, ReplyAccepted,
            ReportReady, Cancelled, IntruderIgnored
        }
        open {}
        transitions {
            ResolveWallet {
                WalletResolved => FreezeTarget,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            FreezeTarget {
                WalletResolved => FreezeTarget,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            QueryLoop {
                WalletResolved => QueryCancelled,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            QueryDispatch {
                WalletResolved => QueryCancelled,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Output task and termination: projection then write, success or failure.
    pub host_output_flow {
        initial: Projection;
        states { Projection, WritingOutput }
        terminal { Reported, OutputFailed }
        events { ProjectionCompleted, ProjectionFailed, WriteCompleted, WriteFailed }
        open {}
        transitions {
            Projection {
                ProjectionCompleted => WritingOutput,
                ProjectionFailed => OutputFailed,
                WriteCompleted => OutputFailed,
                WriteFailed => OutputFailed,
            }
            WritingOutput {
                ProjectionCompleted => OutputFailed,
                ProjectionFailed => OutputFailed,
                WriteCompleted => Reported,
                WriteFailed => OutputFailed,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// v2 position Host flow: lower task/machine answers advance one step,
    /// a terminal decision report moves to projection, and one rendered
    /// document is written exactly once.
    pub(super) host_position_flow {
        initial: NextTask;
        states { NextTask, ProjectReport, WritingOutput }
        terminal { Reported, OutputFailed }
        events {
            TaskAdvanced, TaskStopped, Terminal, Projected, ProjectionFailed,
            Written, WriteFailed
        }
        open {}
        transitions {
            NextTask {
                TaskAdvanced => NextTask,
                TaskStopped => ProjectReport,
                Terminal => ProjectReport,
                Projected => OutputFailed,
                ProjectionFailed => OutputFailed,
                Written => OutputFailed,
                WriteFailed => OutputFailed,
            }
            ProjectReport {
                TaskAdvanced => ProjectReport,
                TaskStopped => ProjectReport,
                Terminal => ProjectReport,
                Projected => WritingOutput,
                ProjectionFailed => OutputFailed,
                Written => OutputFailed,
                WriteFailed => OutputFailed,
            }
            WritingOutput {
                TaskAdvanced => WritingOutput,
                TaskStopped => WritingOutput,
                Terminal => WritingOutput,
                Projected => OutputFailed,
                ProjectionFailed => OutputFailed,
                Written => Reported,
                WriteFailed => OutputFailed,
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Lifecycle resource stack: acquisition, one-by-one release, and
    /// reverse-order shutdown on start failure, interruption or shutdown.
    pub host_lifecycle_flow {
        initial: Idle;
        states { Idle, Active, Draining }
        terminal { Released, Failed }
        events {
            Acquire, ReleaseOne, Shutdown, FailStart, Interrupt, ReleaseError,
            Drained, DrainFailed
        }
        open {}
        transitions {
            Idle {
                Acquire => Active,
                ReleaseOne => Idle,
                Shutdown => Released,
                FailStart => Released,
                Interrupt => Released,
                ReleaseError => Failed,
                Drained => Released,
                DrainFailed => Failed,
            }
            Active {
                Acquire => Active,
                ReleaseOne => Active,
                Shutdown => Draining,
                FailStart => Draining,
                Interrupt => Draining,
                ReleaseError => Failed,
                Drained => Released,
                DrainFailed => Failed,
            }
            Draining {
                Acquire => Draining,
                ReleaseOne => Draining,
                Shutdown => Draining,
                FailStart => Draining,
                Interrupt => Draining,
                ReleaseError => Draining,
                Drained => Released,
                DrainFailed => Failed,
            }
        }
    }
}
