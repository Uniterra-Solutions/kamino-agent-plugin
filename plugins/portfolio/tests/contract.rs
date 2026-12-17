//! Contract tests for the portfolio plugin task machine.

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    portfolio_read_flow,
};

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
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &[
            "Begin",
            "BeginSection",
            "PageLoaded",
            "NextPage",
            "PageLoaded",
            "SectionEnded",
            "Finalize",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "ReadingSections",
            "ReadingPages",
            "ReadingPages",
            "ReadingPages",
            "ReadingPages",
            "ReadingSections",
            "Finalizing",
            "CompleteEvidence",
        ],
    );
    assert_machine(
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &[
            "Begin",
            "BeginSection",
            "PageLoaded",
            "DuplicateCursorStop",
            "Finalize",
            "ReachPartial",
        ],
        &[
            "Accepted",
            "ReadingSections",
            "ReadingPages",
            "ReadingPages",
            "ReadingSections",
            "Finalizing",
            "PartialEvidence",
        ],
    );
    assert_machine(
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &["NetworkUnsupported"],
        &["Accepted", "Unsupported"],
    );
}

struct ScriptedTransport {
    body: String,
}

impl HttpTransport for ScriptedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        assert!(request.url.contains("section=lending"));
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
    let body = r#"{"section":"lending","indexed":true,"appliedSlot":10,"minSlot":10,"records":[]}"#;
    let request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending],
    };
    let config = PortfolioConfig::new("https://contract.test/v1");
    let first = PortfolioTask::new(
        &ScriptedTransport {
            body: body.to_string(),
        },
        config.clone(),
    )
    .run(&request, Timestamp::from_millis(NOW));
    let second = PortfolioTask::new(
        &OtherTransport {
            body: body.to_string(),
        },
        config,
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(first.terminal, portfolio_read_flow::State::CompleteEvidence);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.evidence, first.evidence);
}
