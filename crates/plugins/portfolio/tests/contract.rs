//! Contract tests for the portfolio plugin task machine.

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{MintDecimalsCatalog, MintDecimalsEntry, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    read_sections_flow,
};

fn mint_decimals_catalog() -> MintDecimalsCatalog {
    MintDecimalsCatalog {
        page_version: "portfolio-positions@2026-12-18.1".to_string(),
        contract_version: "wallet-positions/v1".to_string(),
        reference_date: "2026-12-18".to_string(),
        source: "test".to_string(),
        notes: "test".to_string(),
        mints: vec![
            ("USDC", "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", 6),
            ("cbBTC", "cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij", 8),
            ("WSOL", "So11111111111111111111111111111111111111112", 9),
            ("USDT", "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", 6),
            ("KMNO", "KMNo3nJsBXfcpJTVhZcXLW7RmTwTt4GVFE7suUBo9sS", 6),
        ]
        .into_iter()
        .map(|(symbol, mint, decimals)| MintDecimalsEntry {
            symbol: symbol.to_string(),
            mint: mint.to_string(),
            decimals,
        })
        .collect(),
    }
}

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-contract".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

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
fn portfolio_task_machine_has_declared_transition_paths() {
    assert_machine(
        "read_sections_flow",
        &read_sections_flow::SPEC,
        &[
            "Begin",
            "ResponseReceived",
            "SectionsChecked",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "Requesting",
            "Translating",
            "Finalizing",
            "CompleteEvidence",
        ],
    );
    assert_machine(
        "read_sections_flow",
        &read_sections_flow::SPEC,
        &["Begin", "RequestFailed", "ReachFailed"],
        &["Accepted", "Requesting", "Finalizing", "Failed"],
    );
    assert_machine(
        "read_sections_flow",
        &read_sections_flow::SPEC,
        &["Begin", "RequestFailed", "ReachTimeout"],
        &["Accepted", "Requesting", "Finalizing", "UnavailableTimeout"],
    );
    assert_machine(
        "read_sections_flow",
        &read_sections_flow::SPEC,
        &["NetworkUnsupported"],
        &["Accepted", "Unsupported"],
    );
    assert!(read_sections_flow::SPEC.open.is_empty());
    assert!(
        read_sections_flow::State::Accepted
            .step(read_sections_flow::Event::ReachComplete)
            .is_none()
    );
    assert!(
        read_sections_flow::State::Finalizing
            .step(read_sections_flow::Event::Begin)
            .is_none()
    );
}

struct ScriptedTransport {
    body: String,
}

impl HttpTransport for ScriptedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        assert_eq!(
            request.url,
            format!("https://contract.test/portfolio/{WALLET_A}")
        );
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

struct OtherTransport {
    body: String,
}

impl HttpTransport for OtherTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

#[test]
fn portfolio_task_contract_is_implementation_independent() {
    let body = r#"{
      "timestamp":"2026-12-17T12:00:00.000Z",
      "sections":{"lending":{"indexed":true,"positionsRefreshedOn":"2026-12-17T11:00:00.000Z","pricesRefreshedOn":"2026-12-17T11:30:00.000Z","errors":[],"appliedSlot":10}},
      "lending":[]
    }"#;
    let request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending],
    };
    let config = PortfolioConfig::new("https://contract.test");
    let first = PortfolioTask::new(
        &ScriptedTransport {
            body: body.to_string(),
        },
        config.clone(),
        &mint_decimals_catalog(),
    )
    .run(&request, Timestamp::from_millis(NOW));
    let second = PortfolioTask::new(
        &OtherTransport {
            body: body.to_string(),
        },
        config,
        &mint_decimals_catalog(),
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(first.terminal, read_sections_flow::State::CompleteEvidence);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.evidence, first.evidence);
}
