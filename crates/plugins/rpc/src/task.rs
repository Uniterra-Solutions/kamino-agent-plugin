//! RPC exchange task state machine and terminal result classes.
//!
//! The machine advances from acceptance through sending, receiving, decoding
//! and finalizing to a terminal class. It contains no waiting, retry or backoff
//! state; timeout, retry and backoff are Host scheduling outside the machine.
//! Plugins return only these typed result classes, never a control retryable
//! decision; the Host retry table selects retry versus stop.

uniclaviger_kernel::machine! {
    /// ReadAccount operation: accepted -> send -> receive -> decode -> terminal.
    pub read_account_flow {
        initial: Accepted;
        states { Accepted, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnavailableTimeout, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Failed, Unsupported
        }
        events {
            Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
            HttpRefused, BudgetExhausted, DuplicateCursorStop, DecodeFailed,
            UnsupportedQuery, ReachComplete, ReachTimeout, ReachRefused,
            ReachBudget, ReachDuplicateCursor, ReachFailed, ReachUnsupported
        }
        open {}
        transitions {
            Accepted {
                Accept => Sending,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
                DuplicateCursorStop => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachTimeout => UnavailableTimeout,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
                ReachUnsupported => Unsupported,
            }
        }
        reject {
            Accepted {
                Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DuplicateCursorStop, DecodeFailed,
                UnsupportedQuery, ReachComplete, ReachTimeout, ReachRefused,
                ReachBudget, ReachDuplicateCursor, ReachFailed, ReachUnsupported
            }
            Sending {
                Accept, Receive, Decode, HttpRefused, BudgetExhausted,
                DuplicateCursorStop, DecodeFailed, UnsupportedQuery,
                ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachFailed, ReachUnsupported
            }
            Receiving {
                Accept, Send, Decode, TransportTimedOut, TransportFailed,
                BudgetExhausted, DuplicateCursorStop, DecodeFailed,
                ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachFailed, ReachUnsupported
            }
            Decoding {
                Accept, Send, Receive, TransportTimedOut, TransportFailed,
                HttpRefused, UnsupportedQuery, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachDuplicateCursor, ReachFailed,
                ReachUnsupported
            }
            Finalizing {
                Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DuplicateCursorStop, DecodeFailed,
                UnsupportedQuery
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ScanAccounts page operation: requested -> send -> receive -> decode ->
    /// terminal. It owns account-scan request encoding, response/account
    /// decoding, cursor and context-slot handling and typed result classes.
    /// Waiting, retry and backoff stay in the Host outside the machine.
    pub scan_accounts_flow {
        initial: Requested;
        states { Requested, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnavailableTimeout, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Failed, Unsupported
        }
        events {
            Start, Send, TransportTimedOut, TransportFailed, Receive,
            HttpRefused, UnsupportedQuery, Decode, DecodeFailed,
            BudgetExhausted, DuplicateCursorStop, ReachComplete, ReachTimeout,
            ReachRefused, ReachBudget, ReachDuplicateCursor, ReachFailed,
            ReachUnsupported
        }
        open {}
        transitions {
            Requested {
                Start => Sending,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
                DuplicateCursorStop => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachTimeout => UnavailableTimeout,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
                ReachUnsupported => Unsupported,
            }
        }
        reject {
        Requested {
            Send, TransportTimedOut, TransportFailed, Receive, HttpRefused,
            UnsupportedQuery, Decode, DecodeFailed, BudgetExhausted,
            DuplicateCursorStop, ReachComplete, ReachTimeout, ReachRefused,
            ReachBudget, ReachDuplicateCursor, ReachFailed, ReachUnsupported
        }
        Sending {
            Start, Receive, HttpRefused, UnsupportedQuery, Decode,
            DecodeFailed, BudgetExhausted, DuplicateCursorStop, ReachComplete,
            ReachTimeout, ReachRefused, ReachBudget, ReachDuplicateCursor,
            ReachFailed, ReachUnsupported
        }
        Receiving {
            Start, Send, TransportTimedOut, TransportFailed, Decode,
            DecodeFailed, BudgetExhausted, DuplicateCursorStop, ReachComplete,
            ReachTimeout, ReachRefused, ReachBudget, ReachDuplicateCursor,
            ReachFailed, ReachUnsupported
        }
        Decoding {
            Start, Send, TransportTimedOut, TransportFailed, Receive,
            HttpRefused, UnsupportedQuery, ReachComplete, ReachTimeout,
            ReachRefused, ReachBudget, ReachDuplicateCursor, ReachFailed,
            ReachUnsupported
        }
        Finalizing {
            Start, Send, TransportTimedOut, TransportFailed, Receive,
            HttpRefused, UnsupportedQuery, Decode, DecodeFailed,
            BudgetExhausted, DuplicateCursorStop
        }
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the ScanAccounts operation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ScanAccountsResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl ScanAccountsResultClass {
    pub fn terminal_state(self) -> scan_accounts_flow::State {
        match self {
            Self::Complete => scan_accounts_flow::State::Complete,
            Self::UnavailableTimeout => scan_accounts_flow::State::UnavailableTimeout,
            Self::Refused => scan_accounts_flow::State::Refused,
            Self::StoppedByBudget => scan_accounts_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => scan_accounts_flow::State::StoppedDuplicateCursor,
            Self::Failed => scan_accounts_flow::State::Failed,
            Self::Unsupported => scan_accounts_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: scan_accounts_flow::State) -> Option<Self> {
        match state {
            scan_accounts_flow::State::Complete => Some(Self::Complete),
            scan_accounts_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            scan_accounts_flow::State::Refused => Some(Self::Refused),
            scan_accounts_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            scan_accounts_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            scan_accounts_flow::State::Failed => Some(Self::Failed),
            scan_accounts_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the RPC exchange task.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ReadAccountResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl ReadAccountResultClass {
    pub fn terminal_state(self) -> read_account_flow::State {
        match self {
            Self::Complete => read_account_flow::State::Complete,
            Self::UnavailableTimeout => read_account_flow::State::UnavailableTimeout,
            Self::Refused => read_account_flow::State::Refused,
            Self::StoppedByBudget => read_account_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => read_account_flow::State::StoppedDuplicateCursor,
            Self::Failed => read_account_flow::State::Failed,
            Self::Unsupported => read_account_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: read_account_flow::State) -> Option<Self> {
        match state {
            read_account_flow::State::Complete => Some(Self::Complete),
            read_account_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            read_account_flow::State::Refused => Some(Self::Refused),
            read_account_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            read_account_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            read_account_flow::State::Failed => Some(Self::Failed),
            read_account_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

uniclaviger_kernel::machine! {
    /// Complete position snapshot read: endpoint check -> network check ->
    /// full scan -> consistent batch -> terminal. No waiting or scheduling
    /// state lives in the table.
    pub position_read_flow {
        initial: Accepted;
        states {
            Accepted, EndpointCheck, NetworkCheck, Scanning, Batching, Finalizing
        }
        terminal {
            Complete, Unsupported, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Unavailable, Failed
        }
        events {
            Accept, EndpointRejected, EndpointAccepted,
            NetworkRejected, NetworkStopped, NetworkVerified,
            ScanComplete, ScanStopped,
            BatchComplete, BatchStopped,
            ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
            ReachDuplicateCursor, ReachUnavailable, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => EndpointCheck,
            }
            EndpointCheck {
                EndpointRejected => Finalizing,
                EndpointAccepted => NetworkCheck,
            }
            NetworkCheck {
                NetworkRejected => Finalizing,
                NetworkStopped => Finalizing,
                NetworkVerified => Scanning,
            }
            Scanning {
                ScanComplete => Batching,
                ScanStopped => Finalizing,
            }
            Batching {
                BatchComplete => Finalizing,
                BatchStopped => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachUnsupported => Unsupported,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnavailable => Unavailable,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                EndpointRejected, EndpointAccepted, NetworkRejected, NetworkStopped,
                NetworkVerified, ScanComplete, ScanStopped, BatchComplete,
                BatchStopped, ReachComplete, ReachUnsupported, ReachRefused,
                ReachBudget, ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            EndpointCheck {
                Accept, NetworkRejected, NetworkStopped, NetworkVerified,
                ScanComplete, ScanStopped, BatchComplete, BatchStopped,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            NetworkCheck {
                Accept, EndpointRejected, EndpointAccepted, ScanComplete,
                ScanStopped, BatchComplete, BatchStopped, ReachComplete,
                ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Scanning {
                Accept, EndpointRejected, EndpointAccepted, NetworkRejected,
                NetworkStopped, NetworkVerified, BatchComplete, BatchStopped,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Batching {
                Accept, EndpointRejected, EndpointAccepted, NetworkRejected,
                NetworkStopped, NetworkVerified, ScanComplete, ScanStopped,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Finalizing {
                Accept, EndpointRejected, EndpointAccepted, NetworkRejected,
                NetworkStopped, NetworkVerified, ScanComplete, ScanStopped,
                BatchComplete, BatchStopped
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ReadBatch single final getMultipleAccounts operation: validate retained
    /// request -> one confirmed RPC exchange -> decode all accounts -> terminal.
    /// No scanning, retry, sleep, endpoint switch or scheduling state lives here.
    pub read_batch_flow {
        initial: Accepted;
        states { Accepted, Validating, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, Unsupported, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Unavailable, Failed
        }
        events {
            Accept, RequestValid, RequestInvalid,
            Send, TransportTimedOut, TransportFailed,
            Receive, HttpRefused, UnsupportedQuery,
            Decode, DecodeFailed, BudgetExhausted,
            ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
            ReachDuplicateCursor, ReachUnavailable, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Sending,
                RequestInvalid => Finalizing,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachUnsupported => Unsupported,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnavailable => Unavailable,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Send, TransportTimedOut,
                TransportFailed, Receive, HttpRefused, UnsupportedQuery,
                Decode, DecodeFailed, BudgetExhausted, ReachComplete,
                ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Validating {
                Accept, Send, TransportTimedOut, TransportFailed, Receive,
                HttpRefused, UnsupportedQuery, Decode, DecodeFailed,
                BudgetExhausted, ReachComplete, ReachUnsupported, ReachRefused,
                ReachBudget, ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Sending {
                Accept, RequestValid, RequestInvalid, Receive, HttpRefused,
                UnsupportedQuery, Decode, DecodeFailed, BudgetExhausted,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Send, TransportTimedOut,
                TransportFailed, Decode, DecodeFailed, BudgetExhausted,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Send, TransportTimedOut,
                TransportFailed, Receive, HttpRefused, UnsupportedQuery,
                ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
                ReachDuplicateCursor, ReachUnavailable, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Send, TransportTimedOut,
                TransportFailed, Receive, HttpRefused, UnsupportedQuery,
                Decode, DecodeFailed, BudgetExhausted
            }
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the ReadBatch operation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ReadBatchResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl ReadBatchResultClass {
    pub fn terminal_state(self) -> read_batch_flow::State {
        match self {
            Self::Complete => read_batch_flow::State::Complete,
            Self::UnavailableTimeout => read_batch_flow::State::Unavailable,
            Self::Refused => read_batch_flow::State::Refused,
            Self::StoppedByBudget => read_batch_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => read_batch_flow::State::StoppedDuplicateCursor,
            Self::Failed => read_batch_flow::State::Failed,
            Self::Unsupported => read_batch_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: read_batch_flow::State) -> Option<Self> {
        match state {
            read_batch_flow::State::Complete => Some(Self::Complete),
            read_batch_flow::State::Unavailable => Some(Self::UnavailableTimeout),
            read_batch_flow::State::Refused => Some(Self::Refused),
            read_batch_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            read_batch_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            read_batch_flow::State::Failed => Some(Self::Failed),
            read_batch_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the complete position read task.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionReadResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl PositionReadResultClass {
    pub fn terminal_state(self) -> position_read_flow::State {
        match self {
            Self::Complete => position_read_flow::State::Complete,
            Self::UnavailableTimeout => position_read_flow::State::Unavailable,
            Self::Refused => position_read_flow::State::Refused,
            Self::StoppedByBudget => position_read_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => position_read_flow::State::StoppedDuplicateCursor,
            Self::Failed => position_read_flow::State::Failed,
            Self::Unsupported => position_read_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: position_read_flow::State) -> Option<Self> {
        match state {
            position_read_flow::State::Complete => Some(Self::Complete),
            position_read_flow::State::Unavailable => Some(Self::UnavailableTimeout),
            position_read_flow::State::Refused => Some(Self::Refused),
            position_read_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            position_read_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            position_read_flow::State::Failed => Some(Self::Failed),
            position_read_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

uniclaviger_kernel::machine! {
    /// CheckNetwork operation: one getGenesisHash exchange and mainnet
    /// genesis verification -> terminal. No waiting or scheduling state lives
    /// here.
    pub check_network_flow {
        initial: Accepted;
        states { Accepted, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnavailableTimeout, Refused, StoppedByBudget,
            Failed, Unsupported
        }
        events {
            Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
            HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery,
            ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
            ReachFailed, ReachUnsupported
        }
        open {}
        transitions {
            Accepted {
                Accept => Sending,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachTimeout => UnavailableTimeout,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachFailed => Failed,
                ReachUnsupported => Unsupported,
            }
        }
        reject {
            Accepted {
                Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery,
                ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
                ReachFailed, ReachUnsupported
            }
            Sending {
                Accept, Receive, Decode, HttpRefused, BudgetExhausted,
                DecodeFailed, UnsupportedQuery, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Receiving {
                Accept, Send, Decode, TransportTimedOut, TransportFailed,
                BudgetExhausted, DecodeFailed, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Decoding {
                Accept, Send, Receive, TransportTimedOut, TransportFailed,
                HttpRefused, UnsupportedQuery, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Finalizing {
                Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery
            }
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the CheckNetwork operation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CheckNetworkResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        Failed,
        Unsupported,
    }
}

impl CheckNetworkResultClass {
    pub fn terminal_state(self) -> check_network_flow::State {
        match self {
            Self::Complete => check_network_flow::State::Complete,
            Self::UnavailableTimeout => check_network_flow::State::UnavailableTimeout,
            Self::Refused => check_network_flow::State::Refused,
            Self::StoppedByBudget => check_network_flow::State::StoppedByBudget,
            Self::Failed => check_network_flow::State::Failed,
            Self::Unsupported => check_network_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: check_network_flow::State) -> Option<Self> {
        match state {
            check_network_flow::State::Complete => Some(Self::Complete),
            check_network_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            check_network_flow::State::Refused => Some(Self::Refused),
            check_network_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            check_network_flow::State::Failed => Some(Self::Failed),
            check_network_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

uniclaviger_kernel::machine! {
    /// ReadTransaction operation: one getTransaction exchange -> decode the
    /// transaction result -> terminal. It never constructs, signs or submits
    /// a transaction and contains no waiting or scheduling state.
    pub read_transaction_flow {
        initial: Accepted;
        states { Accepted, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnavailableTimeout, Refused, StoppedByBudget,
            Failed, Unsupported
        }
        events {
            Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
            HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery,
            ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
            ReachFailed, ReachUnsupported
        }
        open {}
        transitions {
            Accepted {
                Accept => Sending,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachTimeout => UnavailableTimeout,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachFailed => Failed,
                ReachUnsupported => Unsupported,
            }
        }
        reject {
            Accepted {
                Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery,
                ReachComplete, ReachTimeout, ReachRefused, ReachBudget,
                ReachFailed, ReachUnsupported
            }
            Sending {
                Accept, Receive, Decode, HttpRefused, BudgetExhausted,
                DecodeFailed, UnsupportedQuery, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Receiving {
                Accept, Send, Decode, TransportTimedOut, TransportFailed,
                BudgetExhausted, DecodeFailed, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Decoding {
                Accept, Send, Receive, TransportTimedOut, TransportFailed,
                HttpRefused, UnsupportedQuery, ReachComplete, ReachTimeout,
                ReachRefused, ReachBudget, ReachFailed, ReachUnsupported
            }
            Finalizing {
                Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
                HttpRefused, BudgetExhausted, DecodeFailed, UnsupportedQuery
            }
        }
    }
}

uniclaviger_kernel::data! {
    /// Terminal result classes exposed by the ReadTransaction operation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ReadTransactionResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        Failed,
        Unsupported,
    }
}

impl ReadTransactionResultClass {
    pub fn terminal_state(self) -> read_transaction_flow::State {
        match self {
            Self::Complete => read_transaction_flow::State::Complete,
            Self::UnavailableTimeout => read_transaction_flow::State::UnavailableTimeout,
            Self::Refused => read_transaction_flow::State::Refused,
            Self::StoppedByBudget => read_transaction_flow::State::StoppedByBudget,
            Self::Failed => read_transaction_flow::State::Failed,
            Self::Unsupported => read_transaction_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: read_transaction_flow::State) -> Option<Self> {
        match state {
            read_transaction_flow::State::Complete => Some(Self::Complete),
            read_transaction_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            read_transaction_flow::State::Refused => Some(Self::Refused),
            read_transaction_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            read_transaction_flow::State::Failed => Some(Self::Failed),
            read_transaction_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}
