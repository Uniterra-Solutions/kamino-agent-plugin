//! Contract tests for the RPC exchange plugin declarations.

use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_rpc::{
    DataSlice, RpcCallOutcome, RpcCallRequest, RpcHttpRequest, RpcHttpResponse, RpcQuery,
    RpcResultClass, RpcTaskOutcome, RpcTransport, RpcTransportError, ScanAccountsRequest,
    rpc_exchange_flow, scan_accounts_flow,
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
fn rpc_exchange_machine_has_declared_paths_and_no_waiting_states() {
    assert!(
        rpc_exchange_flow::SPEC.open.is_empty(),
        "rpc_exchange_flow must close open states with explicit reject cells"
    );
    assert_machine(
        "rpc_exchange_flow",
        &rpc_exchange_flow::SPEC,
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
        "rpc_exchange_flow",
        &rpc_exchange_flow::SPEC,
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
    for state in rpc_exchange_flow::SPEC
        .states
        .iter()
        .chain(rpc_exchange_flow::SPEC.events.iter())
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
fn every_result_class_maps_to_its_terminal_state() {
    let classes = [
        RpcResultClass::Complete,
        RpcResultClass::UnavailableTimeout,
        RpcResultClass::Refused,
        RpcResultClass::StoppedByBudget,
        RpcResultClass::StoppedDuplicateCursor,
        RpcResultClass::Failed,
        RpcResultClass::Unsupported,
    ];
    for class in classes {
        let terminal = class.terminal_state();
        assert_eq!(RpcResultClass::from_terminal(terminal), Some(class));
    }
    for nonterminal_state in [
        rpc_exchange_flow::State::Accepted,
        rpc_exchange_flow::State::Sending,
        rpc_exchange_flow::State::Receiving,
        rpc_exchange_flow::State::Decoding,
        rpc_exchange_flow::State::Finalizing,
    ] {
        assert_eq!(RpcResultClass::from_terminal(nonterminal_state), None);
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

    let account_info = RpcCallRequest {
        url: "https://example.invalid/rpc".to_string(),
        query: RpcQuery::AccountInfo {
            address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
        },
    };
    let account_encoded = serde_json::to_string(&account_info).unwrap();
    assert_eq!(
        serde_json::from_str::<RpcCallRequest>(&account_encoded).unwrap(),
        account_info
    );

    let outcome = RpcCallOutcome {
        result_class: RpcResultClass::Complete,
        context_slot: Some(Slot(77)),
        accounts: vec![ChainAccount {
            address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
            owner: AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
            data: vec![4, 5, 6],
            slot: Some(Slot(77)),
        }],
        next_cursor: Some("cursor-2".to_string()),
        stop_reason: Some(StopReason::LimitReached),
    };
    let terminal = RpcResultClass::Complete.terminal_state();
    let task_outcome = RpcTaskOutcome::new(terminal, outcome.clone());
    assert_eq!(task_outcome.result_class, RpcResultClass::Complete);
    assert_eq!(task_outcome.outcome, outcome);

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
