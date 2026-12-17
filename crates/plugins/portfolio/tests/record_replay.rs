//! Record-and-replay tests for the portfolio plugin.

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    portfolio_read_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const NOW: i64 = 1_700_000_000_000;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-replay".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

// ---------------------------------------------------------------------------
// Portfolio replay: recorded public de-identified sample
// ---------------------------------------------------------------------------

struct RecordedTransport {
    body: String,
    calls: std::cell::RefCell<Vec<String>>,
}

impl HttpTransport for RecordedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

#[test]
fn portfolio_replays_recorded_public_sample_without_network() {
    let body = fixture("public-deidentified-sample.json");
    assert!(body.contains("\"fixture_id\": \"public_deidentified_sample_2026_12_17\""));
    let request = PortfolioReadRequest {
        target: target(),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let transport = RecordedTransport {
        body,
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let outcome = PortfolioTask::new(&transport, PortfolioConfig::new("https://recorded.test/v1"))
        .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(
        outcome.terminal,
        portfolio_read_flow::State::PartialEvidence
    );
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert_eq!(
        outcome.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(outcome.evidence.sections.len(), 8);
    assert_eq!(transport.calls.borrow().len(), 8);
    assert_eq!(outcome.evidence.observed_at, Timestamp::from_millis(NOW));
    assert!(
        outcome
            .evidence
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
    );

    // Replaying the same recorded response a second time gives identical evidence.
    let second_transport = RecordedTransport {
        body: fixture("public-deidentified-sample.json"),
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let replay = PortfolioTask::new(
        &second_transport,
        PortfolioConfig::new("https://recorded.test/v1"),
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(replay.evidence, outcome.evidence);
}
