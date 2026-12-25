//! T06 endpoint isolation tests: one selected mainnet endpoint for the complete
//! position read task and the injected transaction transport, with bounded
//! idempotent read retries and no silent failover.

mod position_support;

use std::time::Duration;

use kamino_agent_component_task_contract::contracts::{CollectKlendTask, TaskContract};
use kamino_agent_data::contracts::{EvidenceOutcome, KlendReadRequest};
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::{
    AccountId, Network, PageVersion, RequestId, Revision, Scope, Slot, Timestamp, WalletAddress,
};
use kamino_agent_host::{HostConfig, HostRetryPolicy, HostTasks, RealTaskRunner};
use kamino_agent_plugin_rpc::{
    PositionReadEndpoint, PositionReadError, PositionReadRequest, PositionReadResultClass,
    PositionReadTask,
};
use serde_json::json;

use position_support::*;

const READ_ENDPOINT: &str = "https://rpc.position-endpoint.invalid/rpc";

fn klend_request(wallet: &str) -> KlendReadRequest {
    KlendReadRequest {
        target: kamino_agent_data::shapes::QueryTarget {
            request_id: RequestId("req-position-endpoint".to_string()),
            scope: Scope::new("default", Network::MainnetBeta),
            wallet: WalletAddress::parse(wallet).unwrap(),
            binding_revision: Revision::INITIAL,
            read_started_at: Timestamp::from_millis(FIXED_NOW_MILLIS),
            page_version: PageVersion::new(PAGE_VERSION),
        },
        program_id: AccountId::new(KLEND_PROGRAM_ID),
    }
}

fn position_request(endpoint: &str) -> PositionReadRequest {
    PositionReadRequest::new(
        PositionReadEndpoint::parse(endpoint).unwrap(),
        Network::MainnetBeta,
        WalletAddress::parse(VECTOR_WALLET).unwrap(),
        AccountId::new(MARKET_7U3),
        vec![AccountId::new(RESERVE_7U3)],
        None,
    )
    .unwrap()
}

#[test]
fn position_read_uses_one_scripted_endpoint_and_complete_confirmed_scan_batch() {
    let rpc = ScriptedRpc::from_fixture();
    let endpoint = rpc.endpoint().to_string();
    rpc.push_http_json(
        "getMultipleAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": [null]}),
    );
    let request = position_request(&endpoint);
    let read = rpc.read_transport();
    let outcome = PositionReadTask::new(&read).run(&request);

    assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(FIXED_SLOT)));
    assert_eq!(
        outcome.genesis_hash,
        Some(AccountId::new(FIXED_GENESIS_HASH))
    );
    assert!(outcome.scanned_accounts.is_empty());
    assert_eq!(outcome.batch_accounts.len(), 1);
    assert!(outcome.batch_accounts[0].account.is_none());

    rpc.assert_methods(&[
        "getGenesisHash",
        "getProgramAccounts",
        "getMultipleAccounts",
    ]);
    rpc.assert_single_endpoint(&endpoint);
    assert!(
        rpc.trace()
            .iter()
            .all(|entry| entry.transport == TransportKind::Read),
        "position read must stay on the read transport"
    );
    let trace = rpc.trace();
    assert_eq!(trace[0].url, endpoint);
    assert_eq!(trace[1].url, endpoint);
    assert_eq!(trace[2].url, endpoint);
    assert_eq!(trace[1].params[1]["commitment"], "confirmed");
    assert_eq!(trace[1].params[1]["withContext"], true);
    assert_eq!(trace[1].params[1]["encoding"], "base64");
    assert_eq!(trace[1].params[1]["filters"].as_array().unwrap().len(), 3);
    assert_eq!(trace[2].params[1]["minContextSlot"], FIXED_SLOT);

    // Invalid URL and non-mainnet are rejected before transport I/O; redirects
    // are refused without following or retrying.
    assert!(PositionReadEndpoint::parse("https://user:pass@rpc.example/rpc").is_err());
    let redirect_rpc = ScriptedRpc::empty(READ_ENDPOINT);
    redirect_rpc.push_http_body("getGenesisHash", 302, "{}");
    let redirect =
        PositionReadTask::new(&redirect_rpc.read_transport()).run(&position_request(READ_ENDPOINT));
    assert_eq!(redirect.result_class, PositionReadResultClass::Refused);
    assert_eq!(redirect.error, Some(PositionReadError::Redirected));
    redirect_rpc.assert_methods(&["getGenesisHash"]);
    redirect_rpc.assert_single_endpoint(READ_ENDPOINT);
}

#[test]
fn host_read_retries_bounded_same_endpoint_and_never_falls_back() {
    let root = TempRoot::new("position-endpoint");
    let rpc = ScriptedRpc::empty(READ_ENDPOINT);
    rpc.push_transport_error("getProgramAccounts", ScriptResponse::TransportTimeout);
    rpc.push_http_body("getProgramAccounts", 429, "{}");
    rpc.push_http_json(
        "getProgramAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": []}),
    );
    let portfolio = ForbiddenPortfolioTransport::new();
    let metrics = ForbiddenMetricsTransport::new();
    let portfolio_probe = portfolio.clone();
    let metrics_probe = metrics.clone();
    let sleeper = RecordingSleeper::new();
    let config = HostConfig::standard()
        .with_rpc_url(rpc.endpoint())
        .with_retry_policy(HostRetryPolicy::new(
            3,
            Duration::from_millis(100),
            Duration::from_millis(250),
        ));
    let mut tasks = RealTaskRunner::live_with_sources(
        root.store(),
        &config,
        Box::new(rpc.read_transport()),
        Box::new(portfolio),
        Box::new(metrics),
        Box::new(sleeper.clone()),
    );

    let evidence =
        tasks.collect_klend(CollectKlendTask::descriptor(), klend_request(VECTOR_WALLET));
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    rpc.assert_methods(&[
        "getProgramAccounts",
        "getProgramAccounts",
        "getProgramAccounts",
    ]);
    rpc.assert_single_endpoint(READ_ENDPOINT);
    assert_eq!(
        sleeper.sleeps(),
        vec![Duration::from_millis(100), Duration::from_millis(200)]
    );
    portfolio_probe.assert_no_calls();
    metrics_probe.assert_no_calls();

    // Exhausting the bounded retries still never switches endpoint.
    let exhausted_rpc = ScriptedRpc::empty(READ_ENDPOINT);
    for _ in 0..3 {
        exhausted_rpc.push_transport_error("getProgramAccounts", ScriptResponse::TransportTimeout);
    }
    let exhausted_sleeper = RecordingSleeper::new();
    let config = HostConfig::standard()
        .with_rpc_url(exhausted_rpc.endpoint())
        .with_retry_policy(HostRetryPolicy::new(
            3,
            Duration::from_millis(10),
            Duration::from_millis(50),
        ));
    let mut exhausted = RealTaskRunner::live_with_sources(
        root.store(),
        &config,
        Box::new(exhausted_rpc.read_transport()),
        Box::new(ForbiddenPortfolioTransport::new()),
        Box::new(ForbiddenMetricsTransport::new()),
        Box::new(exhausted_sleeper.clone()),
    );
    let evidence =
        exhausted.collect_klend(CollectKlendTask::descriptor(), klend_request(VECTOR_WALLET));
    assert_eq!(evidence.outcome, EvidenceOutcome::TimedOut);
    exhausted_rpc.assert_methods(&[
        "getProgramAccounts",
        "getProgramAccounts",
        "getProgramAccounts",
    ]);
    exhausted_rpc.assert_single_endpoint(READ_ENDPOINT);
    assert_eq!(exhausted_sleeper.count(), 2);

    // A non-retryable refusal stops immediately with one call, no sleep.
    let refused_rpc = ScriptedRpc::empty(READ_ENDPOINT);
    refused_rpc.push_http_body("getProgramAccounts", 400, "{}");
    let refused_sleeper = RecordingSleeper::new();
    let config = HostConfig::standard()
        .with_rpc_url(refused_rpc.endpoint())
        .with_retry_policy(HostRetryPolicy::new(
            4,
            Duration::from_millis(10),
            Duration::from_millis(50),
        ));
    let mut refused = RealTaskRunner::live_with_sources(
        root.store(),
        &config,
        Box::new(refused_rpc.read_transport()),
        Box::new(ForbiddenPortfolioTransport::new()),
        Box::new(ForbiddenMetricsTransport::new()),
        Box::new(refused_sleeper.clone()),
    );
    let evidence =
        refused.collect_klend(CollectKlendTask::descriptor(), klend_request(VECTOR_WALLET));
    assert_eq!(evidence.outcome, EvidenceOutcome::Rejected);
    refused_rpc.assert_methods(&["getProgramAccounts"]);
    refused_rpc.assert_single_endpoint(READ_ENDPOINT);
    assert_eq!(refused_sleeper.count(), 0);
}

#[test]
fn transaction_transport_is_fully_injected_on_the_same_selected_endpoint() {
    let root = TempRoot::new("position-tx-endpoint");
    let rpc = ScriptedRpc::from_fixture();
    let endpoint = rpc.endpoint().to_string();
    rpc.push_http_json(
        "getMultipleAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": [null]}),
    );
    let config = HostConfig::standard().with_rpc_url(&endpoint);
    let mut tasks = RealTaskRunner::live_with_sources(
        root.store(),
        &config,
        Box::new(rpc.read_transport()),
        Box::new(ForbiddenPortfolioTransport::new()),
        Box::new(ForbiddenMetricsTransport::new()),
        Box::new(RecordingSleeper::new()),
    )
    .with_write_transport(Box::new(rpc.tx_transport()));

    assert_eq!(tasks.latest_blockhash().unwrap().blockhash, FIXED_BLOCKHASH);
    assert_eq!(
        tasks
            .read_rent_exemption(1_032, Slot(FIXED_SLOT))
            .unwrap()
            .lamports(),
        1_000_000
    );
    assert_eq!(tasks.block_height().unwrap(), FIXED_BLOCK_HEIGHT);

    let read = rpc.read_transport();
    let outcome = PositionReadTask::new(&read).run(&position_request(&endpoint));
    assert_eq!(outcome.result_class, PositionReadResultClass::Complete);

    rpc.assert_methods(&[
        "getLatestBlockhash",
        "getMinimumBalanceForRentExemption",
        "getBlockHeight",
        "getGenesisHash",
        "getProgramAccounts",
        "getMultipleAccounts",
    ]);
    rpc.assert_single_endpoint(&endpoint);
    let trace = rpc.trace();
    assert!(
        trace
            .iter()
            .any(|entry| entry.transport == TransportKind::Tx)
    );
    assert!(
        trace
            .iter()
            .any(|entry| entry.transport == TransportKind::Read)
    );
    assert!(trace.iter().all(|entry| entry.url == endpoint));
    assert!(rpc.sent_transaction_bytes().is_empty());
}

#[test]
fn read_only_query_endpoint_rejects_non_mainnet_or_invalid_before_io() {
    let root = TempRoot::new("position-bad-endpoint");
    for endpoint in [
        "https://api.devnet.solana.com",
        "https://api.testnet.solana.com",
        "ftp://rpc.example.invalid/rpc",
        "not-a-url",
    ] {
        let rpc = ScriptedRpc::empty(endpoint);
        let sleeper = RecordingSleeper::new();
        let config = HostConfig::standard()
            .with_rpc_url(endpoint)
            .with_retry_policy(HostRetryPolicy::new(
                3,
                Duration::from_millis(10),
                Duration::from_millis(50),
            ));
        let mut tasks = RealTaskRunner::live_with_sources(
            root.store(),
            &config,
            Box::new(rpc.read_transport()),
            Box::new(ForbiddenPortfolioTransport::new()),
            Box::new(ForbiddenMetricsTransport::new()),
            Box::new(sleeper.clone()),
        );
        let evidence =
            tasks.collect_klend(CollectKlendTask::descriptor(), klend_request(VECTOR_WALLET));
        assert_ne!(evidence.outcome, EvidenceOutcome::Complete, "{endpoint}");
        rpc.assert_no_calls();
        assert_eq!(sleeper.count(), 0);
    }
}
