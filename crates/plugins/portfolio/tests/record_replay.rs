//! Record-and-replay tests for the portfolio plugin.

use std::collections::BTreeSet;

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

const REAL_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MAINNET_BASE: &str = "https://api.kamino.finance";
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

fn target_for(wallet_text: &str) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-replay".to_string()),
        scope: scope(),
        wallet: wallet(wallet_text),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn decimal(text: &str) -> ObservationValue {
    ObservationValue::Decimal(ExactDecimal::parse(text).unwrap())
}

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

struct StatusTransport {
    status: u16,
    calls: std::cell::RefCell<Vec<String>>,
}

impl HttpTransport for StatusTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Ok(HttpResponse::new(self.status, ""))
    }
}

struct TimeoutTransport {
    calls: std::cell::RefCell<Vec<String>>,
}

impl HttpTransport for TimeoutTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Err(TransportError::Timeout)
    }
}

#[test]
fn portfolio_mainnet_base_endpoint_replays_real_contract_fixture() {
    let body = fixture("contracts/portfolio-wallet-2026-12-18.json");
    let request = PortfolioReadRequest {
        target: target_for(REAL_WALLET),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let transport = RecordedTransport {
        body,
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let outcome = PortfolioTask::new(
        &transport,
        PortfolioConfig::new(MAINNET_BASE),
        &mint_decimals_catalog(),
    )
    .run(&request, Timestamp::from_millis(NOW));

    assert_eq!(
        outcome.terminal,
        portfolio_read_flow::State::CompleteEvidence
    );
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert_eq!(outcome.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(outcome.evidence.sections.len(), 8);
    assert_eq!(
        transport.calls.borrow().as_slice(),
        &[format!(
            "https://api.kamino.finance/portfolio/{REAL_WALLET}"
        )]
    );
    assert!(
        transport
            .calls
            .borrow()
            .iter()
            .all(|url| !url.contains('?') && url.ends_with(REAL_WALLET))
    );
    assert_eq!(
        outcome.evidence.source.locator,
        format!("https://api.kamino.finance/portfolio/{REAL_WALLET}")
    );
    assert_eq!(
        outcome.evidence.slot_range,
        Some(SlotRange::new(
            Some(Slot(483_058_427)),
            Some(Slot(483_058_428))
        ))
    );

    for section in &outcome.evidence.sections {
        assert_eq!(section.outcome, SectionOutcome::Responded);
        assert!(section.applied_slot.is_some());
        assert!(section.issue.is_none());
    }
    let indexed: BTreeSet<PortfolioSection> = outcome
        .evidence
        .sections
        .iter()
        .filter(|section| section.indexed == Some(true))
        .map(|section| section.section)
        .collect();
    assert_eq!(
        indexed,
        BTreeSet::from([PortfolioSection::Lending, PortfolioSection::WithdrawTickets,])
    );

    let obligations: BTreeSet<String> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.account")
        .filter_map(|observation| match &observation.value {
            ObservationValue::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        obligations,
        BTreeSet::from([
            "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh".to_string(),
            "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw".to_string(),
        ])
    );
    let markets: BTreeSet<String> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.market")
        .filter_map(|observation| match &observation.value {
            ObservationValue::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        markets,
        BTreeSet::from([
            "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF".to_string(),
            "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk".to_string(),
        ])
    );

    let net_values: Vec<ObservationValue> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.net_value")
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(
        net_values,
        vec![
            decimal("737.60939324302273186"),
            decimal("1080.2990506048607736"),
        ]
    );
    let ltvs: Vec<ObservationValue> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.ltv")
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(ltvs, vec![decimal("0.51022263998174182702"), decimal("0")]);
    let yields: Vec<ObservationValue> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.applicable_yield")
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(
        yields,
        vec![
            decimal("0.063975835534544707253"),
            decimal("0.0849606473620903"),
        ]
    );
    let net_value = outcome
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.net_value")
        .unwrap();
    assert_eq!(net_value.unit, Unit::Usd);
    assert_eq!(net_value.slot, Some(Slot(483_058_428)));
    assert_eq!(
        net_value.data_time,
        Some(Timestamp::from_millis(1_796_440_666_574))
    );
    let ltv = outcome
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.ltv")
        .unwrap();
    assert_eq!(ltv.unit, Unit::Ratio);
    let yield_obs = outcome
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.applicable_yield")
        .unwrap();
    assert_eq!(yield_obs.unit, Unit::Ratio);

    let deposits: Vec<&Observation> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .collect();
    assert_eq!(deposits.len(), 2);
    assert!(deposits.iter().all(|observation| {
        observation.unit == Unit::TokenAmount(6)
            && observation.line.as_ref().map(|line| line.direction) == Some(Direction::Deposit)
            && observation.line.as_ref().unwrap().mint
                == MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string())
    }));
    assert!(deposits.iter().any(|observation| {
        observation.value == decimal("1326.1120594980909914")
            && observation.line.as_ref().unwrap().mint
                == MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string())
    }));
    let borrows: Vec<&Observation> = outcome
        .evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.borrow_quantity")
        .collect();
    assert_eq!(borrows.len(), 1);
    assert_eq!(borrows[0].value, decimal("0.013112271859785104317"));
    assert_eq!(borrows[0].unit, Unit::TokenAmount(8));
    assert_eq!(
        borrows[0].line.as_ref().unwrap().mint,
        MintId("cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij".to_string())
    );
    assert_eq!(
        borrows[0].line.as_ref().unwrap().reserve,
        Some(AccountId::new(
            "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK"
        ))
    );

    let first_key = outcome
        .evidence
        .observations
        .iter()
        .find(|observation| {
            observation.field.as_str() == "borrowing.account"
                && observation.value
                    == ObservationValue::Text(
                        "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh".to_string(),
                    )
        })
        .unwrap()
        .key
        .clone();
    let field_value = |field: &str| {
        outcome
            .evidence
            .observations
            .iter()
            .find(|observation| observation.key == first_key && observation.field.as_str() == field)
            .unwrap_or_else(|| panic!("missing {field}"))
            .value
            .clone()
    };
    assert_eq!(
        field_value("borrowing.classification"),
        ObservationValue::Text("Vanilla".to_string())
    );
    assert_eq!(
        field_value("borrowing.total_deposit_value"),
        decimal("1325.8531095962327992")
    );
    assert_eq!(
        field_value("borrowing.total_borrow_value"),
        decimal("588.24371635321006734")
    );
    assert_eq!(
        field_value("borrowing.max_ltv"),
        decimal("0.80000000000000000003")
    );
    assert_eq!(
        field_value("borrowing.liquidation_ltv"),
        decimal("0.90000000000000000002")
    );
    assert_eq!(
        field_value("borrowing.leverage"),
        decimal("1.7975003053674499024")
    );
    assert_eq!(
        field_value("borrowing.base_apy"),
        decimal("0.063975835534544707253")
    );
    assert_eq!(field_value("borrowing.farm_rewards_apy"), decimal("0"));
    assert_eq!(field_value("borrowing.asset_yield_apy"), decimal("0"));
    assert_eq!(
        field_value("borrowing.deposit_symbol"),
        ObservationValue::Text("USDC".to_string())
    );
    assert_eq!(
        field_value("borrowing.deposit_price"),
        decimal("0.99980473")
    );
    assert_eq!(field_value("borrowing.deposit_max_ltv"), decimal("0.8"));
    assert_eq!(
        field_value("borrowing.deposit_liquidation_ltv"),
        decimal("0.9")
    );
    assert_eq!(
        field_value("borrowing.deposit_mint"),
        ObservationValue::Text("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string())
    );
    assert_eq!(
        field_value("borrowing.borrow_symbol"),
        ObservationValue::Text("cbBTC".to_string())
    );
    assert_eq!(
        field_value("borrowing.borrow_price"),
        decimal("44862.07444778")
    );
    assert_eq!(field_value("borrowing.borrow_factor"), decimal("1.15"));
    assert_eq!(
        field_value("borrowing.borrow_farm_rewards_apy"),
        decimal("0")
    );

    // Replaying the same recorded response a second time gives identical evidence.
    let second_transport = RecordedTransport {
        body: fixture("contracts/portfolio-wallet-2026-12-18.json"),
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let replay = PortfolioTask::new(
        &second_transport,
        PortfolioConfig::new(MAINNET_BASE),
        &mint_decimals_catalog(),
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(replay.evidence, outcome.evidence);
}

#[test]
fn real_contract_http_and_timeout_failures_are_gaps_not_empty() {
    let request = PortfolioReadRequest {
        target: target_for(REAL_WALLET),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let read_at = Timestamp::from_millis(NOW);

    for (status, expected_outcome, expected_issue) in [
        (404u16, EvidenceOutcome::Failed, IssueCode::MissingSection),
        (500, EvidenceOutcome::Failed, IssueCode::SourceFailed),
        (429, EvidenceOutcome::LimitReached, IssueCode::LimitReached),
    ] {
        let transport = StatusTransport {
            status,
            calls: std::cell::RefCell::new(Vec::new()),
        };
        let outcome = PortfolioTask::new(
            &transport,
            PortfolioConfig::new(MAINNET_BASE),
            &mint_decimals_catalog(),
        )
        .run(&request, read_at);
        assert_eq!(outcome.evidence.outcome, expected_outcome);
        assert!(outcome.evidence.observations.is_empty());
        assert!(
            outcome
                .evidence
                .issues
                .iter()
                .any(|issue| issue.code == expected_issue)
        );
        assert_eq!(outcome.evidence.sections.len(), 8);
        assert_eq!(outcome.evidence.unexamined.len(), 8);
    }

    let timeout_transport = TimeoutTransport {
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let timed_out = PortfolioTask::new(
        &timeout_transport,
        PortfolioConfig::new(MAINNET_BASE),
        &mint_decimals_catalog(),
    )
    .run(&request, read_at);
    assert_eq!(timed_out.evidence.outcome, EvidenceOutcome::TimedOut);
    assert!(timed_out.evidence.observations.is_empty());
    assert!(
        timed_out
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::Timeout)
    );
    assert_eq!(timed_out.evidence.unexamined.len(), 8);
}
