//! Contract tests for the RPC exchange plugin declarations.

use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_rpc::{
    CheckNetworkOutcome, CheckNetworkRequest, CheckNetworkResultClass, DataSlice, ReadAccountError,
    ReadAccountOutcome, ReadAccountRequest, ReadAccountResultClass, ReadBatchError,
    ReadBatchOutcome, ReadBatchResultClass, ReadTransactionRequest, ReadTransactionResultClass,
    RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError, ScanAccountsRequest,
    check_network_flow, read_account_flow, read_batch_flow, read_transaction_flow,
    scan_accounts_flow,
};

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn read_account_machine_has_declared_paths_and_no_waiting_states() {
    assert!(
        read_account_flow::SPEC.open.is_empty(),
        "read_account_flow must close open states with explicit reject cells"
    );
    assert_machine(
        "read_account_flow",
        &read_account_flow::SPEC,
        &["Accept", "Send", "Receive", "Decode", "ReachComplete"],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Complete",
        ],
    );
    assert_machine(
        "read_account_flow",
        &read_account_flow::SPEC,
        &[
            "Accept",
            "TransportTimedOut",
            "Receive",
            "DecodeFailed",
            "ReachTimeout",
        ],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "UnavailableTimeout",
        ],
    );
    for state in read_account_flow::SPEC
        .states
        .iter()
        .chain(read_account_flow::SPEC.events.iter())
    {
        let lower = state.to_ascii_lowercase();
        for forbidden in ["wait", "retry", "backoff", "sleep", "poll"] {
            assert!(
                !lower.contains(forbidden),
                "rpc machine must not contain scheduling state or event {state}"
            );
        }
    }
}

#[test]
fn scan_accounts_machine_has_declared_paths_and_closed_open() {
    assert!(
        scan_accounts_flow::SPEC.open.is_empty(),
        "scan_accounts_flow must close open states with explicit reject cells"
    );
    validate_machine(&scan_accounts_flow::SPEC).unwrap();
    assert_machine(
        "scan_accounts_flow",
        &scan_accounts_flow::SPEC,
        &["Start", "Send", "Receive", "Decode", "ReachComplete"],
        &[
            "Requested",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Complete",
        ],
    );
    assert_machine(
        "scan_accounts_flow",
        &scan_accounts_flow::SPEC,
        &[
            "Start",
            "TransportTimedOut",
            "Receive",
            "DecodeFailed",
            "ReachTimeout",
        ],
        &[
            "Requested",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "UnavailableTimeout",
        ],
    );
    for state in scan_accounts_flow::SPEC
        .states
        .iter()
        .chain(scan_accounts_flow::SPEC.events.iter())
    {
        let lower = state.to_ascii_lowercase();
        for forbidden in ["wait", "retry", "backoff", "sleep", "poll"] {
            assert!(
                !lower.contains(forbidden),
                "scan machine must not contain scheduling state or event {state}"
            );
        }
    }
}

#[test]
fn read_batch_machine_has_declared_paths_and_closed_open() {
    assert!(
        read_batch_flow::SPEC.open.is_empty(),
        "read_batch_flow must close open states with explicit reject cells"
    );
    validate_machine(&read_batch_flow::SPEC).unwrap();
    assert_machine(
        "read_batch_flow",
        &read_batch_flow::SPEC,
        &[
            "Accept",
            "RequestValid",
            "Send",
            "Receive",
            "Decode",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "Validating",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Complete",
        ],
    );
    assert_machine(
        "read_batch_flow",
        &read_batch_flow::SPEC,
        &[
            "Accept",
            "RequestValid",
            "TransportTimedOut",
            "Receive",
            "DecodeFailed",
            "ReachUnavailable",
        ],
        &[
            "Accepted",
            "Validating",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Unavailable",
        ],
    );
    assert_machine(
        "read_batch_flow",
        &read_batch_flow::SPEC,
        &["Accept", "RequestInvalid", "ReachUnsupported"],
        &["Accepted", "Validating", "Finalizing", "Unsupported"],
    );
    for state in read_batch_flow::SPEC
        .states
        .iter()
        .chain(read_batch_flow::SPEC.events.iter())
    {
        let lower = state.to_ascii_lowercase();
        for forbidden in ["wait", "retry", "backoff", "sleep", "poll"] {
            assert!(
                !lower.contains(forbidden),
                "rpc machine must not contain scheduling state or event {state}"
            );
        }
    }
    for class in [
        ReadBatchResultClass::Complete,
        ReadBatchResultClass::UnavailableTimeout,
        ReadBatchResultClass::Refused,
        ReadBatchResultClass::StoppedByBudget,
        ReadBatchResultClass::StoppedDuplicateCursor,
        ReadBatchResultClass::Failed,
        ReadBatchResultClass::Unsupported,
    ] {
        let terminal = class.terminal_state();
        assert_eq!(ReadBatchResultClass::from_terminal(terminal), Some(class));
    }
    let outcome = ReadBatchOutcome {
        terminal: read_batch_flow::State::Finalizing,
        result_class: ReadBatchResultClass::Failed,
        context_slot: None,
        min_context_slot: Slot(1),
        batch: None,
        stop_reason: Some(StopReason::SourceFailed),
        error: Some(ReadBatchError::MalformedResponse),
    };
    assert!(matches!(
        outcome.task_result(),
        uniclaviger_data::position::PositionTaskResult::Failed(_)
    ));
}

#[test]
fn every_result_class_maps_to_its_terminal_state() {
    let classes = [
        ReadAccountResultClass::Complete,
        ReadAccountResultClass::UnavailableTimeout,
        ReadAccountResultClass::Refused,
        ReadAccountResultClass::StoppedByBudget,
        ReadAccountResultClass::StoppedDuplicateCursor,
        ReadAccountResultClass::Failed,
        ReadAccountResultClass::Unsupported,
    ];
    for class in classes {
        let terminal = class.terminal_state();
        assert_eq!(ReadAccountResultClass::from_terminal(terminal), Some(class));
    }
    for nonterminal_state in [
        read_account_flow::State::Accepted,
        read_account_flow::State::Sending,
        read_account_flow::State::Receiving,
        read_account_flow::State::Decoding,
        read_account_flow::State::Finalizing,
    ] {
        assert_eq!(
            ReadAccountResultClass::from_terminal(nonterminal_state),
            None
        );
    }
}

struct RecordingTransport {
    response: Result<RpcHttpResponse, RpcTransportError>,
}

impl RpcTransport for RecordingTransport {
    fn post(&self, _request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        self.response.clone()
    }
}

#[test]
fn declared_query_outcome_and_transport_types_are_importable_and_round_trip() {
    let program_accounts = ScanAccountsRequest {
        url: "https://example.invalid/rpc".to_string(),
        program_id: AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
        filters: vec![AccountFilter {
            offset: 64,
            value: vec![1, 2, 3],
        }],
        data_slice: Some(DataSlice {
            offset: 8,
            length: 32,
        }),
        cursor: Some("cursor-1".to_string()),
        min_context_slot: Some(Slot(77)),
        confirmed: true,
    };
    let encoded = serde_json::to_string(&program_accounts).unwrap();
    let decoded: ScanAccountsRequest = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, program_accounts);

    let account_info = ReadAccountRequest {
        url: "https://example.invalid/rpc".to_string(),
        address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
        confirmed: false,
    };
    let account_encoded = serde_json::to_string(&account_info).unwrap();
    assert_eq!(
        serde_json::from_str::<ReadAccountRequest>(&account_encoded).unwrap(),
        account_info
    );

    let outcome = ReadAccountOutcome {
        terminal: read_account_flow::State::Finalizing,
        result_class: ReadAccountResultClass::Complete,
        context_slot: Some(Slot(77)),
        account: Some(ChainAccount {
            address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
            owner: AccountId::new("KLend2g3cP87fffoy8q1mMqGKjrxjC8boSyAYavgmjD"),
            data: vec![4, 5, 6],
            slot: Some(Slot(77)),
        }),
        stop_reason: Some(StopReason::LimitReached),
        error: Some(ReadAccountError::RateLimited),
    };
    let terminal = ReadAccountResultClass::Complete.terminal_state();
    assert_eq!(terminal, read_account_flow::State::Complete);
    assert_eq!(outcome.result_class, ReadAccountResultClass::Complete);

    let transport = RecordingTransport {
        response: Ok(RpcHttpResponse {
            status: 200,
            body: "{}".to_string(),
        }),
    };
    let response = transport
        .post(&RpcHttpRequest {
            url: program_accounts.url,
            body: "{\"jsonrpc\":\"2.0\"}".to_string(),
        })
        .unwrap();
    assert_eq!(response.status, 200);
}

#[test]
fn check_network_and_read_transaction_machines_are_closed_and_bounded() {
    assert!(
        check_network_flow::SPEC.open.is_empty(),
        "check_network_flow must close open states with explicit reject cells"
    );
    validate_machine(&check_network_flow::SPEC).unwrap();
    assert_machine(
        "check_network_flow",
        &check_network_flow::SPEC,
        &["Accept", "Send", "Receive", "Decode", "ReachComplete"],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Complete",
        ],
    );
    assert_machine(
        "check_network_flow",
        &check_network_flow::SPEC,
        &[
            "Accept",
            "TransportTimedOut",
            "Receive",
            "DecodeFailed",
            "ReachTimeout",
        ],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "UnavailableTimeout",
        ],
    );
    assert!(
        read_transaction_flow::SPEC.open.is_empty(),
        "read_transaction_flow must close open states with explicit reject cells"
    );
    validate_machine(&read_transaction_flow::SPEC).unwrap();
    assert_machine(
        "read_transaction_flow",
        &read_transaction_flow::SPEC,
        &["Accept", "Send", "Receive", "Decode", "ReachComplete"],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "Complete",
        ],
    );
    assert_machine(
        "read_transaction_flow",
        &read_transaction_flow::SPEC,
        &[
            "Accept",
            "TransportTimedOut",
            "Receive",
            "DecodeFailed",
            "ReachTimeout",
        ],
        &[
            "Accepted",
            "Sending",
            "Receiving",
            "Decoding",
            "Finalizing",
            "UnavailableTimeout",
        ],
    );
    for state in check_network_flow::SPEC
        .states
        .iter()
        .chain(check_network_flow::SPEC.events.iter())
        .chain(read_transaction_flow::SPEC.states.iter())
        .chain(read_transaction_flow::SPEC.events.iter())
    {
        let lower = state.to_ascii_lowercase();
        for forbidden in ["wait", "retry", "backoff", "sleep", "poll"] {
            assert!(
                !lower.contains(forbidden),
                "rpc machine must not contain scheduling state or event {state}"
            );
        }
    }
    for class in [
        CheckNetworkResultClass::Complete,
        CheckNetworkResultClass::UnavailableTimeout,
        CheckNetworkResultClass::Refused,
        CheckNetworkResultClass::StoppedByBudget,
        CheckNetworkResultClass::Failed,
        CheckNetworkResultClass::Unsupported,
    ] {
        let terminal = class.terminal_state();
        assert_eq!(
            CheckNetworkResultClass::from_terminal(terminal),
            Some(class)
        );
    }
    for class in [
        ReadTransactionResultClass::Complete,
        ReadTransactionResultClass::UnavailableTimeout,
        ReadTransactionResultClass::Refused,
        ReadTransactionResultClass::StoppedByBudget,
        ReadTransactionResultClass::Failed,
        ReadTransactionResultClass::Unsupported,
    ] {
        let terminal = class.terminal_state();
        assert_eq!(
            ReadTransactionResultClass::from_terminal(terminal),
            Some(class)
        );
    }
    for nonterminal in [
        check_network_flow::State::Accepted,
        check_network_flow::State::Sending,
        check_network_flow::State::Receiving,
        check_network_flow::State::Decoding,
        check_network_flow::State::Finalizing,
    ] {
        assert_eq!(CheckNetworkResultClass::from_terminal(nonterminal), None);
    }
    for nonterminal in [
        read_transaction_flow::State::Accepted,
        read_transaction_flow::State::Sending,
        read_transaction_flow::State::Receiving,
        read_transaction_flow::State::Decoding,
        read_transaction_flow::State::Finalizing,
    ] {
        assert_eq!(ReadTransactionResultClass::from_terminal(nonterminal), None);
    }
    let network = CheckNetworkRequest {
        url: "https://example.invalid/rpc".to_string(),
    };
    let network_encoded = serde_json::to_string(&network).unwrap();
    assert_eq!(
        serde_json::from_str::<CheckNetworkRequest>(&network_encoded).unwrap(),
        network
    );
    let transaction = ReadTransactionRequest {
        url: "https://example.invalid/rpc".to_string(),
        signature: SignatureBytes::from_bytes([7; 64]),
    };
    let transaction_encoded = serde_json::to_string(&transaction).unwrap();
    assert_eq!(
        serde_json::from_str::<ReadTransactionRequest>(&transaction_encoded).unwrap(),
        transaction
    );
    let outcome = CheckNetworkOutcome {
        terminal: check_network_flow::State::Finalizing,
        result_class: CheckNetworkResultClass::Failed,
        genesis_hash: None,
        stop_reason: Some(StopReason::SourceFailed),
        error: None,
    };
    assert_eq!(outcome.result_class, CheckNetworkResultClass::Failed);
}
