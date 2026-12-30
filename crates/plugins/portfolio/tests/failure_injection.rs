//! Failure injection for the portfolio plugin.

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{MintDecimalsCatalog, MintDecimalsEntry, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    portfolio_read_flow,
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
    Scope::new("config-failure", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-failure".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

struct FnTransport<F>(F);

impl<F> HttpTransport for FnTransport<F>
where
    F: Fn(&HttpRequest) -> Result<HttpResponse, TransportError>,
{
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (self.0)(request)
    }
}

fn empty_section(slot: u64) -> String {
    format!(
        r#"{{"indexed":true,"positionsRefreshedOn":"2026-12-17T11:00:00.000Z","pricesRefreshedOn":"2026-12-17T11:30:00.000Z","errors":[],"appliedSlot":{slot}}}"#
    )
}

fn response_with_lending_only() -> String {
    format!(
        r#"{{
          "timestamp":"2026-12-17T12:00:00.000Z",
          "sections":{{"lending":{}}},
          "lending":[],
          "earn":[]
        }}"#,
        empty_section(10)
    )
}

#[test]
fn portfolio_timeout_refusal_error_format_and_partial_success() {
    let config = PortfolioConfig::new("https://failure.test");
    let read_at = Timestamp::from_millis(NOW);

    let timeout_request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending],
    };
    let timeout = PortfolioTask::new(
        &FnTransport(|request: &HttpRequest| {
            assert_eq!(
                request.url,
                format!("https://failure.test/portfolio/{WALLET_A}")
            );
            Err(TransportError::Timeout)
        }),
        config.clone(),
        &mint_decimals_catalog(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(
        timeout.terminal,
        portfolio_read_flow::State::UnavailableTimeout
    );
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(timeout.evidence.outcome, EvidenceOutcome::TimedOut);
    assert!(
        timeout
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::Timeout)
    );

    let refusal = PortfolioTask::new(
        &FnTransport(|_: &HttpRequest| Ok(HttpResponse::new(403, ""))),
        config.clone(),
        &mint_decimals_catalog(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(refusal.terminal, portfolio_read_flow::State::Refused);
    assert_eq!(refusal.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(
        refusal
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::SourceRejected)
    );

    let error_format = PortfolioTask::new(
        &FnTransport(|_: &HttpRequest| Ok(HttpResponse::ok("{ malformed"))),
        config.clone(),
        &mint_decimals_catalog(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(error_format.terminal, portfolio_read_flow::State::Failed);
    assert_eq!(error_format.evidence.outcome, EvidenceOutcome::Failed);
    assert!(!error_format.evidence.unexamined.is_empty());

    let partial_request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending, PortfolioSection::Earn],
    };
    let partial = PortfolioTask::new(
        &FnTransport(move |_: &HttpRequest| Ok(HttpResponse::ok(response_with_lending_only()))),
        config,
        &mint_decimals_catalog(),
    )
    .run(&partial_request, read_at);
    assert_eq!(
        partial.terminal,
        portfolio_read_flow::State::PartialEvidence
    );
    assert!(matches!(
        partial.evidence.outcome,
        EvidenceOutcome::Partial(_)
    ));
    assert_eq!(partial.evidence.sections.len(), 2);
    assert_eq!(partial.evidence.unexamined.len(), 1);
}
