//! Offline contract tests for the portfolio source plugin.
//!
//! Every HTTP exchange is a local double or a checked-in fixture; no live
//! network is used.

use std::cell::RefCell;
use std::rc::Rc;

use uniclaviger_data::contracts::{
    EvidenceOutcome, ExternalEvidence, PortfolioReadRequest, StopReason,
};
use uniclaviger_data::positions::{MintDecimalsCatalog, MintDecimalsEntry, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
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

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const READ_AT: i64 = 1_700_000_000_000;
const MULTIPLY_LTV_APY_SLOT: u64 = 8;

struct FakeTransport<F> {
    handler: F,
    calls: Rc<RefCell<Vec<String>>>,
}

impl<F> HttpTransport for FakeTransport<F>
where
    F: Fn(&str) -> Result<HttpResponse, TransportError>,
{
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        (self.handler)(&request.url)
    }
}

fn fake<F>(handler: F) -> (FakeTransport<F>, Rc<RefCell<Vec<String>>>)
where
    F: Fn(&str) -> Result<HttpResponse, TransportError>,
{
    let calls = Rc::new(RefCell::new(Vec::new()));
    (
        FakeTransport {
            handler,
            calls: calls.clone(),
        },
        calls,
    )
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn target(network: Network) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-portfolio".to_string()),
        scope: Scope::new("config-default", network),
        wallet: wallet(),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(READ_AT),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn request(sections: &[PortfolioSection]) -> PortfolioReadRequest {
    PortfolioReadRequest {
        target: target(Network::MainnetBeta),
        sections: sections.to_vec(),
    }
}

fn collect<F>(
    handler: F,
    request: &PortfolioReadRequest,
) -> (ExternalEvidence, Rc<RefCell<Vec<String>>>)
where
    F: Fn(&str) -> Result<HttpResponse, TransportError>,
{
    let (transport, calls) = fake(handler);
    let config = PortfolioConfig::new("https://portfolio.test");
    let evidence = PortfolioTask::new(&transport, config, &mint_decimals_catalog())
        .run(request, Timestamp::from_millis(READ_AT))
        .evidence;
    (evidence, calls)
}

fn has_issue(evidence: &ExternalEvidence, code: IssueCode) -> bool {
    evidence.issues.iter().any(|issue| issue.code == code)
}

fn observations_for<'a>(evidence: &'a ExternalEvidence, field: &str) -> Vec<&'a Observation> {
    evidence
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == field)
        .collect()
}

fn observation_for<'a>(evidence: &'a ExternalEvidence, field: &str) -> &'a Observation {
    let matches = observations_for(evidence, field);
    assert_eq!(
        matches.len(),
        1,
        "expected one observation for {field}, found {}",
        matches.len()
    );
    matches[0]
}

fn decimal(text: &str) -> ObservationValue {
    ObservationValue::Decimal(ExactDecimal::parse(text).unwrap())
}

fn section_status(indexed: bool, slot: u64, errors: &str) -> String {
    format!(
        r#"{{"indexed":{indexed},"positionsRefreshedOn":"2026-12-17T11:00:00.000Z","pricesRefreshedOn":"2026-12-17T11:30:00.000Z","errors":[{errors}],"appliedSlot":{slot}}}"#
    )
}

fn wire_response(sections: &[(&str, String)], arrays: &[(&str, &str)]) -> String {
    let sections_json = sections
        .iter()
        .map(|(name, status)| format!(r#""{name}":{status}"#))
        .collect::<Vec<_>>()
        .join(",");
    let arrays_json = arrays
        .iter()
        .map(|(name, array)| format!(r#""{name}":{array}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"timestamp":"2026-12-17T12:00:00.000Z","sections":{{{sections_json}}},{arrays_json}}}"#
    )
}

fn all_sections_valid_empty_body(slot: u64) -> String {
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), section_status(true, slot, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    wire_response(&sections, &arrays)
}

#[test]
fn reads_all_seven_product_sections_and_withdraw_tickets_from_public_sample() {
    let body = fixture("public-deidentified-sample.json");
    let request = request(PortfolioSection::ALL);
    let (evidence, calls) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &request);

    assert_eq!(evidence.target, request.target);
    assert_eq!(evidence.source.origin, SourceOrigin::PortfolioApi);
    assert_eq!(evidence.observed_at, Timestamp::from_millis(READ_AT));
    assert_eq!(
        calls.borrow().as_slice(),
        &[format!("https://portfolio.test/portfolio/{WALLET}")]
    );
    assert_eq!(evidence.sections.len(), 8);
    assert!(evidence.accounts.is_empty());
    assert!(
        matches!(
            evidence.outcome,
            EvidenceOutcome::Partial(StopReason::SourceFailed)
        ),
        "gap issues must make evidence partial, got {:?}",
        evidence.outcome
    );

    let expected_slots = [
        (PortfolioSection::Lending, 2000),
        (PortfolioSection::Multiply, 2001),
        (PortfolioSection::Leverage, 2002),
        (PortfolioSection::Earn, 2003),
        (PortfolioSection::PrivateCredit, 2004),
        (PortfolioSection::Liquidity, 2005),
        (PortfolioSection::Staking, 2006),
        (PortfolioSection::WithdrawTickets, 2007),
    ];
    for (section, slot) in expected_slots {
        let found = evidence
            .sections
            .iter()
            .find(|entry| entry.section == section)
            .unwrap_or_else(|| panic!("missing section evidence for {section:?}"));
        assert_eq!(found.outcome, SectionOutcome::Responded);
        assert_eq!(found.indexed, Some(true));
        assert_eq!(found.applied_slot, Some(Slot(slot)));
        assert_eq!(found.min_slot, None);
        assert_eq!(found.read_at, Timestamp::from_millis(READ_AT));
    }
    let ticket_section = evidence
        .sections
        .iter()
        .find(|entry| entry.section == PortfolioSection::WithdrawTickets)
        .unwrap();
    assert!(ticket_section.stream_held);
    assert_eq!(
        ticket_section.issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::StreamHeld)
    );
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2007))))
    );

    // Lending (Borrowing group): real netValue/LTV/APY and deposit line.
    assert_eq!(
        observation_for(&evidence, "borrowing.market").value,
        ObservationValue::Text("GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.account").value,
        ObservationValue::Text("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.net_value").value,
        decimal("500")
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.ltv").value,
        decimal("0")
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.applicable_yield").value,
        decimal("0.05")
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_usd").value,
        decimal("500")
    );
    let deposit = observation_for(&evidence, "borrowing.deposit_quantity");
    assert_eq!(
        deposit.line.as_ref().map(|line| line.direction),
        Some(Direction::Deposit)
    );
    assert_eq!(deposit.slot, Some(Slot(2000)));
    assert_eq!(
        deposit.data_time,
        Some(Timestamp::from_millis(1_797_505_200_500))
    );

    // Multiply: valuation, ratios, lines and preserved declared mints.
    assert_eq!(
        observation_for(&evidence, "multiply.net_value").value,
        decimal("500")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.ltv").value,
        decimal("0")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.net_apy").value,
        decimal("0.1")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.leverage").value,
        decimal("2.5")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );
    assert!(evidence.observations.iter().any(|observation| {
        observation.field.as_str() == "multiply.deposit_mint"
            && observation.line.as_ref().map(|line| line.direction) == Some(Direction::Deposit)
            && observation.line.as_ref().map(|line| line.mint.0.as_str())
                == Some("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v")
    }));
    assert!(evidence.observations.iter().any(|observation| {
        observation.field.as_str() == "multiply.borrow_mint"
            && observation.line.as_ref().map(|line| line.direction) == Some(Direction::Borrow)
            && observation.line.as_ref().map(|line| line.mint.0.as_str())
                == Some("So11111111111111111111111111111111111111112")
    }));

    // Leverage keeps its own classification and both sides as decimal lines.
    assert_eq!(
        observation_for(&evidence, "leverage.classification").value,
        ObservationValue::Text("leverage".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "leverage.collateral_quantity").value,
        decimal("2")
    );
    assert_eq!(
        observation_for(&evidence, "leverage.debt_quantity").value,
        decimal("0.5")
    );

    // Earn keeps vault mint/balance and explicit unknown APY period.
    assert_eq!(
        observation_for(&evidence, "earn.asset").value,
        ObservationValue::Text("2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "earn.balance_token").value,
        decimal("100")
    );
    assert_eq!(
        observation_for(&evidence, "earn.balance_usd").value,
        decimal("100")
    );
    assert_eq!(
        observation_for(&evidence, "earn.apy").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );

    // Private credit keeps vault identity, label and shares.
    assert_eq!(
        observation_for(&evidence, "private_credit.vault").value,
        ObservationValue::Text("32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "private_credit.product_label").value,
        ObservationValue::Text("example-credit".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "private_credit.share_quantity").value,
        decimal("5")
    );

    // Liquidity keeps strategy, share mint, both component objects and rate.
    assert_eq!(
        observation_for(&evidence, "liquidity.strategy").value,
        ObservationValue::Text("365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.share_mint").value,
        ObservationValue::Text("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.share_quantity").value,
        decimal("3")
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.net_value").value,
        decimal("150")
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.token_a").value,
        decimal("1")
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.token_a")
            .line
            .as_ref()
            .map(|line| line.direction),
        Some(Direction::TokenA)
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.token_b").value,
        decimal("2")
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.yield_rate").value,
        ObservationValue::Missing(MissingReason::PendingVerification)
    );

    // Staking keeps farm, mint, quantity and available sub-account.
    assert_eq!(
        observation_for(&evidence, "staking.farm").value,
        ObservationValue::Text("39ybg5BQPc3tzjNJzKmBESxTDufPTrbfavJVKysGAroV".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "staking.mint").value,
        ObservationValue::Text("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "staking.staked_quantity").value,
        decimal("3")
    );
    assert_eq!(
        observation_for(&evidence, "staking.sub_account").value,
        ObservationValue::Text("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT".to_string())
    );

    // Withdraw ticket keeps zero remaining shares as a real zero and never
    // substitutes ticket shares for the unavailable underlying conversion.
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.ticket_id").value,
        ObservationValue::Text("3Dt1KZuVHSYcQRVHVq2d8NhgUvEAAohaAncNqBBFtfTq".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.remaining_shares").value,
        decimal("0")
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.underlying_quantity").value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.reserve").value,
        ObservationValue::Null
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.vault_or_unlinked").value,
        ObservationValue::Text("32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.invalid_flag").value,
        ObservationValue::Boolean(false)
    );

    for code in [
        IssueCode::StreamHeld,
        IssueCode::RateUnavailable,
        IssueCode::PeriodUnknown,
        IssueCode::PnlTruncated,
        IssueCode::PendingVerification,
        IssueCode::UnknownProduct,
    ] {
        assert!(has_issue(&evidence, code), "missing issue {code:?}");
    }
    assert!(!has_issue(&evidence, IssueCode::MissingSection));
}

#[test]
fn missing_sections_and_unknown_products_preserve_known_information() {
    let body = wire_response(
        &[("lending", section_status(true, 100, ""))],
        &[
            (
                "lending",
                r#"[{"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"10","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10","value":"10"}],"borrows":[]}]"#,
            ),
            (
                "omni",
                r#"[{"name":"Example Omni Position","id":"3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B"}]"#,
            ),
        ],
    );
    let req = request(&[
        PortfolioSection::Lending,
        PortfolioSection::Earn,
        PortfolioSection::Multiply,
    ]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );
    let earn = evidence
        .sections
        .iter()
        .find(|entry| entry.section == PortfolioSection::Earn)
        .unwrap();
    assert_eq!(earn.outcome, SectionOutcome::Missing);
    assert_eq!(
        earn.issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::MissingSection)
    );
    let multiply = evidence
        .sections
        .iter()
        .find(|entry| entry.section == PortfolioSection::Multiply)
        .unwrap();
    assert_eq!(multiply.outcome, SectionOutcome::Missing);

    assert_eq!(
        observation_for(&evidence, "unknown_product.name").value,
        ObservationValue::Text("Example Omni Position".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "unknown_product.id").value,
        ObservationValue::Text("3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B".to_string())
    );
    assert!(has_issue(&evidence, IssueCode::MissingSection));
    assert!(has_issue(&evidence, IssueCode::UnknownProduct));
    assert_eq!(evidence.unexamined.len(), 2);
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
}

#[test]
fn duplicates_and_conflicting_rows_are_preserved() {
    let body = wire_response(
        &[("lending", section_status(true, 1000, ""))],
        &[(
            "lending",
            r#"[
              {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"10","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10","value":"10"}],"borrows":[]},
              {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"11","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"11","value":"11"}],"borrows":[]},
              {"obligation":"oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9","market":"LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY","netValue":"2","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"2","value":"2"}],"borrows":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"0.5","value":"0.5"}]}
            ]"#,
        )],
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, calls) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    assert_eq!(calls.borrow().len(), 1);
    let deposits: Vec<_> = observations_for(&evidence, "borrowing.deposit_quantity")
        .into_iter()
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(deposits, vec![decimal("10"), decimal("11"), decimal("2")]);
    let borrows = observations_for(&evidence, "borrowing.borrow_quantity");
    assert_eq!(borrows.len(), 1);
    assert_eq!(borrows[0].value, decimal("0.5"));
    assert_eq!(evidence.sections[0].outcome, SectionOutcome::Responded);
    assert_eq!(evidence.sections[0].applied_slot, Some(Slot(1000)));
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
}

#[test]
fn indexed_false_with_applied_slot_and_no_errors_is_proven_empty() {
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), section_status(false, 500, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    let body = wire_response(&sections, &arrays);
    let req = request(PortfolioSection::ALL);
    let (evidence, calls) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.observations.is_empty());
    assert!(evidence.issues.is_empty());
    assert!(evidence.unexamined.is_empty());
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(500)), Some(Slot(500))))
    );
    assert!(evidence.sections.iter().all(|section| {
        section.outcome == SectionOutcome::Responded
            && section.indexed == Some(false)
            && section.applied_slot == Some(Slot(500))
    }));
}

#[test]
fn indexed_false_missing_slot_and_contradictory_records_are_reported() {
    let body = wire_response(
        &[
            ("lending", section_status(true, 900, "")),
            (
                "earn",
                r#"{"indexed":false,"positionsRefreshedOn":null,"pricesRefreshedOn":null,"errors":[],"appliedSlot":null}"#.to_string(),
            ),
            (
                "multiply",
                r#"{"indexed":false,"positionsRefreshedOn":"2026-12-17T11:01:00.000Z","pricesRefreshedOn":"2026-12-17T11:31:00.000Z","errors":[],"appliedSlot":901}"#.to_string(),
            ),
        ],
        &[
            (
                "lending",
                r#"[{"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"10","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10","value":"10"}],"borrows":[]}]"#,
            ),
            ("earn", "[]"),
            (
                "multiply",
                r#"[{"obligation":"jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"5","deposits":[],"borrows":[]}]"#,
            ),
        ],
    );
    let req = request(&[
        PortfolioSection::Lending,
        PortfolioSection::Earn,
        PortfolioSection::Multiply,
    ]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    let lending = &evidence.sections[0];
    assert_eq!(lending.applied_slot, Some(Slot(900)));
    assert_eq!(lending.min_slot, None);
    assert!(lending.issue.is_none());
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );

    let earn = &evidence.sections[1];
    assert_eq!(earn.indexed, Some(false));
    assert_eq!(earn.applied_slot, None);
    assert!(has_issue(&evidence, IssueCode::IndexedFalseUnproven));
    assert!(has_issue(&evidence, IssueCode::AppliedSlotUnknown));

    let multiply = &evidence.sections[2];
    assert_eq!(multiply.indexed, Some(false));
    assert_eq!(multiply.applied_slot, Some(Slot(901)));
    assert_eq!(
        multiply.issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::IndexedFalseUnproven)
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(evidence.unexamined.len(), 0);
}

#[test]
fn invalid_and_stream_held_ticket_preserves_known_fields() {
    let token_mint_field = concat!("token", "Mint");
    let ticket_mint = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    let ticket_array = format!(
        r#"[{{"ticket":"3Dt1KZuVHSYcQRVHVq2d8NhgUvEAAohaAncNqBBFtfTq","reserve":null,"{token_mint_field}":"{ticket_mint}","vault":null,"collateralAmount":"0","amount":"2.5","unlinked":true,"invalid":true}}]"#
    );
    let body = wire_response(
        &[(
            "withdrawTickets",
            section_status(
                true,
                2007,
                r#"{"code":"klend-withdraw-ticket-stream-held"}"#,
            ),
        )],
        &[("withdrawTickets", ticket_array.as_str())],
    );
    let req = request(&[PortfolioSection::WithdrawTickets]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    assert!(evidence.sections[0].stream_held);
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.ticket_id").value,
        ObservationValue::Text("3Dt1KZuVHSYcQRVHVq2d8NhgUvEAAohaAncNqBBFtfTq".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.remaining_shares").value,
        decimal("0")
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.underlying_quantity").value,
        decimal("2.5")
    );
    let underlying = observation_for(&evidence, "withdraw_ticket.underlying_quantity");
    assert_eq!(
        underlying.line.as_ref().map(|line| line.mint.0.as_str()),
        Some(ticket_mint)
    );
    assert!(evidence.observations.iter().any(|observation| {
        observation.field.as_str() == "withdraw_ticket.token_mint"
            && observation.value == ObservationValue::Text(ticket_mint.to_string())
    }));
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.reserve").value,
        ObservationValue::Null
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.vault_or_unlinked").value,
        ObservationValue::Text("unlinked".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "withdraw_ticket.invalid_flag").value,
        ObservationValue::Boolean(true)
    );
    for code in [
        IssueCode::StreamHeld,
        IssueCode::WithdrawTicketExpired,
        IssueCode::WithdrawTicketUnlinked,
    ] {
        assert!(has_issue(&evidence, code), "missing issue {code:?}");
    }
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
}

#[test]
fn complete_empty_is_distinct_from_section_errors_with_empty_array() {
    let req = request(PortfolioSection::ALL);
    let empty_body = all_sections_valid_empty_body(500);
    let (empty, _) = collect(move |_| Ok(HttpResponse::ok(empty_body.clone())), &req);
    assert_eq!(empty.outcome, EvidenceOutcome::Complete);
    assert!(empty.observations.is_empty());
    assert!(empty.issues.is_empty());
    assert_eq!(empty.unexamined.len(), 0);
    assert_eq!(
        empty.slot_range,
        Some(SlotRange::new(Some(Slot(500)), Some(Slot(500))))
    );
    assert!(empty.sections.iter().all(|section| {
        section.outcome == SectionOutcome::Responded
            && section.indexed == Some(true)
            && section.applied_slot == Some(Slot(500))
    }));

    let failed_body = wire_response(
        &[(
            "lending",
            section_status(true, 10, r#"{"code":"unrecognized-section-error"}"#),
        )],
        &[("lending", "[]")],
    );
    let failed_req = request(&[PortfolioSection::Lending]);
    let (failed, _) = collect(
        move |_| Ok(HttpResponse::ok(failed_body.clone())),
        &failed_req,
    );
    assert_ne!(failed.outcome, EvidenceOutcome::Complete);
    assert_eq!(failed.sections[0].outcome, SectionOutcome::Responded);
    assert!(has_issue(&failed, IssueCode::SourceFailed));
    assert!(failed.observations.is_empty());
    assert_eq!(failed.sections.len(), 1);
}

#[test]
fn section_error_codes_map_to_rate_price_stream_and_unknown_gaps() {
    let body = wire_response(
        &[
            (
                "withdrawTickets",
                section_status(
                    true,
                    20,
                    r#"{"code":"klend-withdraw-ticket-rate-unavailable"},{"code":"klend-withdraw-ticket-price-unavailable"},{"code":"klend-withdraw-ticket-stream-held"}"#,
                ),
            ),
            (
                "lending",
                section_status(true, 20, r#"{"code":"other-error"}"#),
            ),
        ],
        &[("withdrawTickets", "[]"), ("lending", "[]")],
    );
    let req = request(&[PortfolioSection::WithdrawTickets, PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    for code in [
        IssueCode::RateUnavailable,
        IssueCode::PriceUnavailable,
        IssueCode::StreamHeld,
        IssueCode::SourceFailed,
    ] {
        assert!(has_issue(&evidence, code), "missing issue {code:?}");
    }
    assert!(evidence.sections[0].stream_held);
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
}

#[test]
fn missing_section_metadata_fields_and_malformed_shapes_are_gaps() {
    let body = wire_response(
        &[(
            "lending",
            r#"{"indexed":true,"appliedSlot":10}"#.to_string(),
        )],
        &[("lending", "[]"), ("earn", "[]")],
    );
    let req = request(&[PortfolioSection::Lending, PortfolioSection::Earn]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    assert_ne!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(
        evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::DecodeFailure)
    );
    assert!(has_issue(&evidence, IssueCode::MissingSection));
    let earn = evidence
        .sections
        .iter()
        .find(|section| section.section == PortfolioSection::Earn)
        .unwrap();
    assert_eq!(earn.outcome, SectionOutcome::Missing);

    let missing_applied_slot = wire_response(
        &[(
            "lending",
            r#"{"indexed":true,"positionsRefreshedOn":null,"pricesRefreshedOn":null,"errors":[],"appliedSlot":null}"#.to_string(),
        )],
        &[("lending", "[]")],
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(
        move |_| Ok(HttpResponse::ok(missing_applied_slot.clone())),
        &req,
    );
    assert!(has_issue(&evidence, IssueCode::AppliedSlotUnknown));
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));

    let malformed = r#"{"timestamp":"2026-12-17T12:00:00.000Z","sections":[]}"#.to_string();
    let (malformed_evidence, _) = collect(move |_| Ok(HttpResponse::ok(malformed.clone())), &req);
    assert_eq!(malformed_evidence.outcome, EvidenceOutcome::Failed);
    assert!(has_issue(&malformed_evidence, IssueCode::DecodeFailure));
    assert!(malformed_evidence.observations.is_empty());
    assert_eq!(malformed_evidence.unexamined.len(), 1);
}

#[test]
fn http_status_failures_timeouts_and_malformed_bodies_are_gaps_not_empty() {
    let req = request(&[PortfolioSection::Lending, PortfolioSection::Earn]);

    let (not_found, calls) = collect(move |_| Ok(HttpResponse::new(404, "")), &req);
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(not_found.outcome, EvidenceOutcome::Failed);
    assert!(not_found.observations.is_empty());
    assert_eq!(not_found.unexamined.len(), 2);
    assert!(has_issue(&not_found, IssueCode::MissingSection));
    assert!(
        not_found
            .sections
            .iter()
            .all(|section| section.outcome == SectionOutcome::Missing)
    );

    let (server_failed, _) = collect(move |_| Ok(HttpResponse::new(503, "")), &req);
    assert_eq!(server_failed.outcome, EvidenceOutcome::Failed);
    assert!(server_failed.observations.is_empty());
    assert!(has_issue(&server_failed, IssueCode::SourceFailed));

    let (rate_limited, _) = collect(move |_| Ok(HttpResponse::new(429, "")), &req);
    assert_eq!(rate_limited.outcome, EvidenceOutcome::LimitReached);
    assert!(rate_limited.observations.is_empty());
    assert!(has_issue(&rate_limited, IssueCode::LimitReached));
    assert_eq!(rate_limited.unexamined.len(), 2);

    let (rejected, _) = collect(move |_| Ok(HttpResponse::new(403, "")), &req);
    assert_eq!(rejected.outcome, EvidenceOutcome::Rejected);
    assert!(has_issue(&rejected, IssueCode::SourceRejected));

    let (unauthorized, _) = collect(move |_| Ok(HttpResponse::new(401, "")), &req);
    assert_eq!(unauthorized.outcome, EvidenceOutcome::Rejected);

    let (gateway_timeout, _) = collect(move |_| Ok(HttpResponse::new(504, "")), &req);
    assert_eq!(gateway_timeout.outcome, EvidenceOutcome::TimedOut);
    assert!(has_issue(&gateway_timeout, IssueCode::Timeout));

    let (malformed, _) = collect(move |_| Ok(HttpResponse::ok("{ not json")), &req);
    assert_eq!(malformed.outcome, EvidenceOutcome::Failed);
    assert!(malformed.observations.is_empty());
    assert!(has_issue(&malformed, IssueCode::DecodeFailure));
    assert_eq!(malformed.unexamined.len(), 2);

    let (timed_out, _) = collect(move |_| Err(TransportError::Timeout), &req);
    assert_eq!(timed_out.outcome, EvidenceOutcome::TimedOut);
    assert!(has_issue(&timed_out, IssueCode::Timeout));
    assert!(timed_out.observations.is_empty());
    assert_eq!(timed_out.unexamined.len(), 2);

    let (connection_failed, _) = collect(move |_| Err(TransportError::ConnectionFailed), &req);
    assert_eq!(connection_failed.outcome, EvidenceOutcome::Failed);
    assert!(connection_failed.observations.is_empty());
    assert!(has_issue(&connection_failed, IssueCode::SourceFailed));
}

#[test]
fn unsupported_network_is_reported_without_falling_back_to_mainnet() {
    let req = PortfolioReadRequest {
        target: target(Network::Devnet),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let (evidence, calls) = collect(move |_| panic!("no HTTP call allowed"), &req);

    assert!(calls.borrow().is_empty());
    assert_eq!(evidence.outcome, EvidenceOutcome::Unsupported);
    assert!(has_issue(&evidence, IssueCode::UnsupportedNetwork));
    assert!(evidence.observations.is_empty());
    assert_eq!(evidence.sections.len(), 8);
    assert!(evidence.sections.iter().all(|section| {
        section.outcome == SectionOutcome::Unsupported
            && section.issue.as_ref().map(|issue| issue.code) == Some(IssueCode::UnsupportedNetwork)
    }));
    assert_eq!(evidence.unexamined.len(), 8);
    assert_eq!(evidence.slot_range, None);
}

#[test]
fn price_and_rate_unavailable_never_zero_principal() {
    let body = wire_response(
        &[(
            "lending",
            section_status(
                true,
                10,
                r#"{"code":"klend-withdraw-ticket-price-unavailable"},{"code":"klend-withdraw-ticket-rate-unavailable"}"#,
            ),
        )],
        &[(
            "lending",
            r#"[{"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"100","ltv":"0.5","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10","value":"100"}],"borrows":[]}]"#,
        )],
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_usd").value,
        ObservationValue::Missing(MissingReason::PriceUnavailable)
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.net_value").value,
        ObservationValue::Missing(MissingReason::PriceUnavailable)
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.ltv").value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );
    assert!(has_issue(&evidence, IssueCode::PriceUnavailable));
    assert!(has_issue(&evidence, IssueCode::RateUnavailable));
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
}

#[test]
fn conflicting_duplicate_observations_are_both_preserved() {
    let body = wire_response(
        &[("lending", section_status(true, 42, ""))],
        &[(
            "lending",
            r#"[
              {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10","value":"10"}],"borrows":[]},
              {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"11","value":"11"}],"borrows":[]}
            ]"#,
        )],
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    let deposits: Vec<_> = observations_for(&evidence, "borrowing.deposit_quantity")
        .into_iter()
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(deposits, vec![decimal("10"), decimal("11")]);
}

#[test]
fn wrong_wallet_records_are_not_attributed_and_missing_keys_keep_row() {
    let body = wire_response(
        &[("lending", section_status(true, 77, ""))],
        &[(
            "lending",
            r#"[
              {"obligation":"skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","wallet":"CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"99","value":"99"}],"borrows":[]},
              {"market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","deposits":[{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"7","value":"7"}],"borrows":[]}
            ]"#,
        )],
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    assert!(
        !evidence
            .observations
            .iter()
            .any(|observation| observation.value == decimal("99"))
    );
    assert!(has_issue(&evidence, IssueCode::OwnerMismatch));
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("7")
    );
    assert!(has_issue(&evidence, IssueCode::MissingUniqueKey));
    let fallback = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_eq!(fallback.key.kind, EquityKind::Unknown);
}

#[test]
fn response_wallet_mismatch_rejects_the_whole_response() {
    let body = format!(
        r#"{{
          "wallet":"CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz",
          "timestamp":"2026-12-17T12:00:00.000Z",
          "sections":{{"lending":{}}},
          "lending":[{{"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","deposits":[{{"mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK","amount":"10"}}],"borrows":[]}}]
        }}"#,
        section_status(true, 1, "")
    );
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    assert!(evidence.observations.is_empty());
    assert!(has_issue(&evidence, IssueCode::OwnerMismatch));
    assert_eq!(evidence.sections[0].outcome, SectionOutcome::Failed);
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
}

#[test]
fn multiply_record_keeps_valuation_ratios_lines_and_refresh_times() {
    let body = wire_response(
        &[(
            "multiply",
            format!(
                r#"{{"indexed":true,"positionsRefreshedOn":"2026-12-17T11:00:00.500Z","pricesRefreshedOn":"2026-12-17T11:30:00.000Z","errors":[],"appliedSlot":{MULTIPLY_LTV_APY_SLOT}}}"#
            ),
        )],
        &[(
            "multiply",
            r#"[{"obligation":"jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo","market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq","netValue":"500","ltv":"0.25","netApy":"0.1","leverage":"2.25","deposits":[{"mint":"EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v","symbol":"USDC","amount":"500","value":"500","reserve":"2QzT5CyhU2CWJvezcPerCQgLRMWco4ixEkqR8HFWARYc"}],"borrows":[]}]"#,
        )],
    );
    let (transport, _) = fake(move |_| Ok(HttpResponse::ok(body.clone())));
    let config = PortfolioConfig::new("https://portfolio.test");
    let req = request(&[PortfolioSection::Multiply]);
    let evidence = PortfolioTask::new(&transport, config, &mint_decimals_catalog())
        .run(&req, Timestamp::from_millis(READ_AT))
        .evidence;
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    let section = &evidence.sections[0];
    assert_eq!(
        section.price_updated_at,
        Some(Timestamp::from_millis(1_797_507_000_000))
    );
    assert_eq!(
        section.equity_updated_at,
        Some(Timestamp::from_millis(1_797_505_200_500))
    );
    let net_value = observation_for(&evidence, "multiply.net_value");
    assert_eq!(net_value.value, decimal("500"));
    assert_eq!(net_value.unit, Unit::Usd);
    assert_eq!(net_value.slot, Some(Slot(MULTIPLY_LTV_APY_SLOT)));
    assert_eq!(
        net_value.data_time,
        Some(Timestamp::from_millis(1_797_505_200_500))
    );
    assert_eq!(
        observation_for(&evidence, "multiply.ltv").value,
        decimal("0.25")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.net_apy").value,
        decimal("0.1")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.leverage").value,
        decimal("2.25")
    );
}

#[test]
fn token_quantities_resolve_mint_decimals_explicit_override_and_unknown_fallback() {
    let usdc = [
        "EPjFWdd5", "AufqSSqe", "M2qN1xzy", "bapC8G4w", "EGGkZwyT", "Dt1v",
    ]
    .concat();
    let cbbtc = [
        "cbbtcf3a", "a214zXHb", "iAZQwf41", "22FBYbra", "NdFqgw4i", "Mij",
    ]
    .concat();
    let wsol = [
        "So111111", "11111111", "11111111", "11111111", "11111111", "112",
    ]
    .concat();
    let kmno = [
        "KMNo3nJs", "BXfcpJTV", "hZcXLW7R", "mTwTt4GV", "FE7suUBo", "9sS",
    ]
    .concat();
    let unknown = [
        "MintNotIn",
        "Catalog111",
        "11111111",
        "11111111",
        "11111111",
        "11111111",
    ]
    .concat();

    let sections: Vec<(&str, String)> = [
        "lending",
        "earn",
        "privateCredit",
        "liquidity",
        "staking",
        "withdrawTickets",
    ]
    .into_iter()
    .map(|name| (name, section_status(true, 500, "")))
    .collect();
    let lending = format!(
        r#"[{{"obligation":"ObligationCatalog1111111111111111111111111","market":"MarketCatalog111111111111111111111111111","deposits":[{{"mint":"{usdc}","symbol":"USDC","amount":"10","value":"10","reserve":"ReserveCatalogA"}},{{"mint":"{wsol}","symbol":"SOL","amount":"2","value":"2","reserve":"ReserveCatalogB"}},{{"mint":"{usdc}","symbol":"USDC","amount":"3","value":"3","reserve":"ReserveCatalogC","decimals":10}},{{"mint":"{unknown}","symbol":"USDC","amount":"4","value":"4","reserve":"ReserveCatalogD"}}],"borrows":[{{"mint":"{cbbtc}","symbol":"cbBTC","amount":"1","value":"1","reserve":"ReserveCatalogE"}},{{"mint":"{kmno}","symbol":"KMNO","amount":"5","value":"5","reserve":"ReserveCatalogF"}},{{"mint":"{kmno}","symbol":"KMNO","amount":"5","value":"5","reserve":"ReserveCatalogG","mintDecimals":7}}]}}]"#
    );
    let earn = format!(
        r#"[{{"vault":"EarnVaultCatalog1111111111111111111111111","tokenMint":"{usdc}","amount":"100"}},{{"vault":"EarnVaultOverride111111111111111111111111","tokenMint":"{usdc}","amount":"100","decimals":4}},{{"vault":"EarnVaultUnknown1111111111111111111111111","mint":"{unknown}","amount":"100"}}]"#
    );
    let private_credit = format!(
        r#"[{{"vault":"PrivateCreditCatalog11111111111111111111111","tokenMint":"{cbbtc}","shares":"2"}},{{"vault":"PrivateCreditOverride1111111111111111111111","tokenMint":"{cbbtc}","shares":"2","mint_decimals":3}},{{"vault":"PrivateCreditAmount11111111111111111111111","tokenMint":"{usdc}","amount":"9"}}]"#
    );
    let liquidity = format!(
        r#"[{{"strategy":"StrategyCatalog1111111111111111111111111","shareMint":"{wsol}","share_quantity":"3","tokenA":{{"mint":"{usdc}","amount":"1"}},"tokenB":{{"mint":"{kmno}","amount":"2"}}}},{{"strategy":"StrategyOverride111111111111111111111111","shareMint":"{unknown}","share_quantity":"3","tokenA":{{"mint":"{usdc}","amount":"1","decimals":11}},"tokenB":{{"mint":"{unknown}","amount":"2"}}}},{{"strategy":"StrategySameName111111111111111111111111","shareMint":"{usdc}","share_quantity":"3","tokenA":{{"mint":"{unknown}","symbol":"USDC","amount":"1"}},"tokenB":{{"mint":"{cbbtc}","amount":"2"}}}}]"#
    );
    let staking = format!(
        r#"[{{"farm":"FarmCatalog1111111111111111111111111111","mint":"{kmno}","amount":"5"}},{{"farm":"FarmOverride111111111111111111111111111","mint":"{kmno}","amount":"5","decimals":12}},{{"farm":"FarmUnknown1111111111111111111111111111","mint":"{unknown}","amount":"5"}}]"#
    );
    let withdraw_tickets = format!(
        r#"[{{"ticket":"TicketCatalog1111111111111111111111111","reserve":null,"tokenMint":"{usdc}","collateralAmount":"4","amount":"4"}},{{"ticket":"TicketOverride111111111111111111111111","reserve":null,"tokenMint":"{usdc}","collateralAmount":"4","amount":"4","mint_decimals":2}},{{"ticket":"TicketUnknown1111111111111111111111111","reserve":null,"tokenMint":"{unknown}","collateralAmount":"4","amount":"4"}}]"#
    );
    let body = wire_response(
        &sections,
        &[
            ("lending", lending.as_str()),
            ("earn", earn.as_str()),
            ("privateCredit", private_credit.as_str()),
            ("liquidity", liquidity.as_str()),
            ("staking", staking.as_str()),
            ("withdrawTickets", withdraw_tickets.as_str()),
        ],
    );
    let req = request(&[
        PortfolioSection::Lending,
        PortfolioSection::Earn,
        PortfolioSection::PrivateCredit,
        PortfolioSection::Liquidity,
        PortfolioSection::Staking,
        PortfolioSection::WithdrawTickets,
    ]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    let deposit_units: Vec<(String, u8)> =
        observations_for(&evidence, "borrowing.deposit_quantity")
            .into_iter()
            .map(|observation| {
                (
                    observation
                        .line
                        .as_ref()
                        .unwrap()
                        .reserve
                        .as_ref()
                        .unwrap()
                        .0
                        .clone(),
                    match &observation.unit {
                        Unit::TokenAmount(decimals) => *decimals,
                        other => panic!("unexpected unit {other:?}"),
                    },
                )
            })
            .collect();
    assert_eq!(
        deposit_units,
        vec![
            ("ReserveCatalogA".to_string(), 6),
            ("ReserveCatalogB".to_string(), 9),
            ("ReserveCatalogC".to_string(), 10),
            ("ReserveCatalogD".to_string(), 0),
        ]
    );
    let borrow_units: Vec<(String, u8)> = observations_for(&evidence, "borrowing.borrow_quantity")
        .into_iter()
        .map(|observation| {
            (
                observation
                    .line
                    .as_ref()
                    .unwrap()
                    .reserve
                    .as_ref()
                    .unwrap()
                    .0
                    .clone(),
                match &observation.unit {
                    Unit::TokenAmount(decimals) => *decimals,
                    other => panic!("unexpected unit {other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        borrow_units,
        vec![
            ("ReserveCatalogE".to_string(), 8),
            ("ReserveCatalogF".to_string(), 6),
            ("ReserveCatalogG".to_string(), 7),
        ]
    );

    let mut earn_units: Vec<u8> = observations_for(&evidence, "earn.balance_token")
        .into_iter()
        .map(|observation| match &observation.unit {
            Unit::TokenAmount(decimals) => *decimals,
            other => panic!("unexpected unit {other:?}"),
        })
        .collect();
    earn_units.sort_unstable();
    assert_eq!(earn_units, vec![0, 4, 6]);

    let mut private_share_units: Vec<u8> =
        observations_for(&evidence, "private_credit.share_quantity")
            .into_iter()
            .map(|observation| match &observation.unit {
                Unit::TokenAmount(decimals) => *decimals,
                other => panic!("unexpected unit {other:?}"),
            })
            .collect();
    private_share_units.sort_unstable();
    assert_eq!(private_share_units, vec![3, 6, 8]);
    let private_amount_units: Vec<u8> = observations_for(&evidence, "private_credit.amount")
        .into_iter()
        .map(|observation| match &observation.unit {
            Unit::TokenAmount(decimals) => *decimals,
            other => panic!("unexpected unit {other:?}"),
        })
        .collect();
    assert_eq!(private_amount_units, vec![6]);

    let mut liquidity_share_units: Vec<u8> =
        observations_for(&evidence, "liquidity.share_quantity")
            .into_iter()
            .map(|observation| match &observation.unit {
                Unit::TokenAmount(decimals) => *decimals,
                other => panic!("unexpected unit {other:?}"),
            })
            .collect();
    liquidity_share_units.sort_unstable();
    assert_eq!(liquidity_share_units, vec![0, 6, 9]);
    let liquidity_token_a: Vec<(String, u8)> = observations_for(&evidence, "liquidity.token_a")
        .into_iter()
        .map(|observation| {
            (
                observation.line.as_ref().unwrap().mint.0.clone(),
                match &observation.unit {
                    Unit::TokenAmount(decimals) => *decimals,
                    other => panic!("unexpected unit {other:?}"),
                },
            )
        })
        .collect();
    assert!(liquidity_token_a.contains(&(usdc.clone(), 6)));
    assert!(liquidity_token_a.contains(&(usdc.clone(), 11)));
    assert!(liquidity_token_a.contains(&(unknown.clone(), 0)));
    let liquidity_token_b: Vec<(String, u8)> = observations_for(&evidence, "liquidity.token_b")
        .into_iter()
        .map(|observation| {
            (
                observation.line.as_ref().unwrap().mint.0.clone(),
                match &observation.unit {
                    Unit::TokenAmount(decimals) => *decimals,
                    other => panic!("unexpected unit {other:?}"),
                },
            )
        })
        .collect();
    assert!(liquidity_token_b.contains(&(kmno.clone(), 6)));
    assert!(liquidity_token_b.contains(&(unknown.clone(), 0)));
    assert!(liquidity_token_b.contains(&(cbbtc.clone(), 8)));

    let mut staking_units: Vec<u8> = observations_for(&evidence, "staking.staked_quantity")
        .into_iter()
        .map(|observation| match &observation.unit {
            Unit::TokenAmount(decimals) => *decimals,
            other => panic!("unexpected unit {other:?}"),
        })
        .collect();
    staking_units.sort_unstable();
    assert_eq!(staking_units, vec![0, 6, 12]);

    let mut remaining_units: Vec<u8> =
        observations_for(&evidence, "withdraw_ticket.remaining_shares")
            .into_iter()
            .map(|observation| match &observation.unit {
                Unit::TokenAmount(decimals) => *decimals,
                other => panic!("unexpected unit {other:?}"),
            })
            .collect();
    remaining_units.sort_unstable();
    assert_eq!(remaining_units, vec![0, 2, 6]);
    let mut underlying_units: Vec<u8> =
        observations_for(&evidence, "withdraw_ticket.underlying_quantity")
            .into_iter()
            .map(|observation| match &observation.unit {
                Unit::TokenAmount(decimals) => *decimals,
                other => panic!("unexpected unit {other:?}"),
            })
            .collect();
    underlying_units.sort_unstable();
    assert_eq!(underlying_units, vec![0, 2, 6]);
    let ticket_lines: Vec<(String, u8)> =
        observations_for(&evidence, "withdraw_ticket.underlying_quantity")
            .into_iter()
            .map(|observation| {
                (
                    observation.line.as_ref().unwrap().mint.0.clone(),
                    match &observation.unit {
                        Unit::TokenAmount(decimals) => *decimals,
                        other => panic!("unexpected unit {other:?}"),
                    },
                )
            })
            .collect();
    assert!(ticket_lines.contains(&(usdc.clone(), 6)));
    assert!(ticket_lines.contains(&(unknown.clone(), 0)));
}
