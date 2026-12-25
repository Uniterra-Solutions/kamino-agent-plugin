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
//! * business rules: none in the Host; binding decisions, proposal checks,
//!   report/issue mapping, query correlation/sealing and source validation all
//!   live in the component task machines (`binding_task`, `query_task`);
//! * lifecycle: resource acquisition and reverse-order release are driven by
//!   `host_lifecycle_flow` and the HostLifecycle stack.

kamino_agent_kernel::machine! {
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

kamino_agent_kernel::machine! {
    /// Binding-task advancement driven only by component task outcome classes.
    pub host_binding_flow {
        initial: Start;
        states { Start, Input, Validate, Read, Confirm, Store, Reread }
        terminal { BindingReportReady }
        events {
            AddressInputRequired, AddressValidationRequired, BindingReadRequired,
            ConfirmationRequired, StoreRequired, BindingRereadRequired, ReportReady
        }
        open {}
        transitions {
            Start {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Input {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Validate {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Read {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Confirm {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Store {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
            Reread {
                AddressInputRequired => Input,
                AddressValidationRequired => Validate,
                BindingReadRequired => Read,
                ConfirmationRequired => Confirm,
                StoreRequired => Store,
                BindingRereadRequired => Reread,
                ReportReady => BindingReportReady,
            }
        }
    }
}

kamino_agent_kernel::machine! {
    /// Query-task advancement: read binding -> freeze target -> dispatch
    /// collect -> accept replies -> seal -> report, with interruption/cancel
    /// terminating without a report.
    pub host_query_flow {
        initial: ReadBinding;
        states { ReadBinding, AcquireTarget, QueryLoop, QueryDispatch }
        terminal { QueryReportReady, QueryCancelled }
        events {
            BindingReadSettled, TargetFrozen, DispatchRequired, ReplyAccepted,
            ReportReady, Cancelled, IntruderIgnored
        }
        open {}
        transitions {
            ReadBinding {
                BindingReadSettled => AcquireTarget,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            AcquireTarget {
                BindingReadSettled => AcquireTarget,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            QueryLoop {
                BindingReadSettled => QueryCancelled,
                TargetFrozen => QueryLoop,
                DispatchRequired => QueryDispatch,
                ReplyAccepted => QueryLoop,
                ReportReady => QueryReportReady,
                Cancelled => QueryCancelled,
                IntruderIgnored => QueryLoop,
            }
            QueryDispatch {
                BindingReadSettled => QueryCancelled,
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

kamino_agent_kernel::machine! {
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

kamino_agent_kernel::machine! {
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

kamino_agent_kernel::machine! {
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
