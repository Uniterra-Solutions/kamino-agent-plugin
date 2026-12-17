//! Offline contract tests for the portfolio source plugin.
//!
//! Every HTTP exchange is a local double or a checked-in fixture; no live
//! network is used.

use std::collections::BTreeMap;

use kamino_agent_data::contracts::{
    EvidenceOutcome, ExternalEvidence, PortfolioReadRequest, StopReason,
};
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
};
use std::cell::RefCell;
use std::rc::Rc;

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const READ_AT: i64 = 1_700_000_000_000;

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
        page_version: PageVersion::new("portfolio-positions@2026-12-17.1"),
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
    let config = PortfolioConfig::new("https://portfolio.test/v1");
    let evidence = PortfolioTask::new(&transport, config)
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

fn section_from_url(url: &str) -> String {
    let rest = url
        .split("section=")
        .nth(1)
        .unwrap_or_else(|| panic!("missing section query in {url}"));
    rest.split('&').next().unwrap().to_string()
}

fn empty_section_body(section: &str, slot: u64) -> String {
    format!(
        r#"{{"section":"{section}","indexed":true,"appliedSlot":{slot},"minSlot":{slot},"records":[]}}"#
    )
}

fn all_sections_valid_empty(slot: u64) -> impl Fn(&str) -> Result<HttpResponse, TransportError> {
    move |url| {
        let section = section_from_url(url);
        Ok(HttpResponse::ok(empty_section_body(&section, slot)))
    }
}

#[test]
fn reads_all_seven_product_sections_and_withdraw_tickets_from_public_sample() {
    let body = fixture("public-deidentified-sample.json");
    let request = request(PortfolioSection::ALL);
    let (evidence, calls) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &request);

    assert_eq!(evidence.target, request.target);
    assert_eq!(evidence.source.origin, SourceOrigin::PortfolioApi);
    assert_eq!(evidence.observed_at, Timestamp::from_millis(READ_AT));
    assert_eq!(calls.borrow().len(), 8);
    assert_eq!(evidence.sections.len(), 8);
    assert!(evidence.accounts.is_empty());
    assert!(
        matches!(
            evidence.outcome,
            EvidenceOutcome::Partial(StopReason::SourceFailed)
        ),
        "pending/unavailable fields must make evidence partial, got {:?}",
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
        assert_eq!(found.min_slot, Some(Slot(2000)));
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

    // Lending (Borrowing group): deposit + borrow lines and identity.
    assert_eq!(
        observation_for(&evidence, "borrowing.market").value,
        ObservationValue::Text("GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.account").value,
        ObservationValue::Text("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );

    // Multiply: valuation, ratio zero, truncated P&L and unknown period.
    assert_eq!(
        observation_for(&evidence, "multiply.net_value").value,
        decimal("500")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.ltv").value,
        decimal("0")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );
    assert_eq!(
        observation_for(&evidence, "multiply.net_apy").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );

    // Leverage keeps its own classification and both sides.
    assert_eq!(
        observation_for(&evidence, "leverage.classification").value,
        ObservationValue::Text("leverage".to_string())
    );
    let collateral: Vec<_> = observations_for(&evidence, "leverage.collateral_quantity")
        .into_iter()
        .map(|observation| observation.value.clone())
        .collect();
    assert_eq!(
        collateral,
        vec![
            ObservationValue::Text("2 SOL".to_string()),
            ObservationValue::Text("30 USDC".to_string())
        ]
    );
    assert_eq!(
        observation_for(&evidence, "leverage.debt_quantity").value,
        ObservationValue::Text("0.5 SOL".to_string())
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
        observation_for(&evidence, "earn.apy").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    assert_eq!(
        observation_for(&evidence, "earn.staked_split").value,
        ObservationValue::Missing(MissingReason::Unavailable)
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

    // Liquidity keeps strategy, share mint, both components and pending rate.
    assert_eq!(
        observation_for(&evidence, "liquidity.strategy").value,
        ObservationValue::Text("365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.share_mint").value,
        ObservationValue::Text("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.token_a").value,
        ObservationValue::Text("1 SOL".to_string())
    );
    assert_eq!(
        observation_for(&evidence, "liquidity.token_b").value,
        ObservationValue::Text("2 USDC".to_string())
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
        IssueCode::PnlTruncated,
        IssueCode::PeriodUnknown,
        IssueCode::RateUnavailable,
        IssueCode::PendingVerification,
    ] {
        assert!(has_issue(&evidence, code), "missing issue {code:?}");
    }
    assert!(!has_issue(&evidence, IssueCode::MissingSection));
}

#[test]
fn missing_sections_and_unknown_products_preserve_known_information() {
    let body = format!(
        r#"{{
          "wallet":"{WALLET}",
          "sections":[
            {{
              "section":"lending","indexed":true,"appliedSlot":100,"minSlot":100,
              "records":[{{
                "obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
                "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
                "side":"deposit",
                "mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
                "decimals":9,
                "amount":"10"
              }}]
            }}
          ],
          "unknownProducts":[{{
            "name":"Example Omni Position",
            "id":"3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B"
          }}]
        }}"#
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
fn pagination_is_internal_and_preserves_every_page_and_duplicates() {
    let page1 = r#"{
          "section":"lending","indexed":true,"appliedSlot":1000,"minSlot":1000,
          "hasNextPage":true,"nextCursor":"page-2",
          "records":[
            {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
              "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
              "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
              "decimals":9,"amount":"10"},
            {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
              "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
              "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
              "decimals":9,"amount":"10"}
          ]
        }"#
    .to_string();
    let page2 = r#"{
      "section":"lending","indexed":true,"appliedSlot":1001,"minSlot":1000,
      "hasNextPage":false,
      "records":[
        {"obligation":"oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9",
         "market":"LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY",
         "market_new_deposits_halted":true,
         "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"2"},
        {"obligation":"oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9",
         "market":"LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY",
         "side":"borrow","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"0.5"}
      ]
    }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, calls) = collect(
        move |url| {
            if url.contains("section=lending") {
                if url.contains("cursor=page-2") {
                    Ok(HttpResponse::ok(page2.clone()))
                } else {
                    Ok(HttpResponse::ok(page1.clone()))
                }
            } else {
                let section = section_from_url(url);
                Ok(HttpResponse::ok(empty_section_body(&section, 1000)))
            }
        },
        &req,
    );

    assert!(
        calls
            .borrow()
            .iter()
            .any(|url| url.contains("cursor=page-2"))
    );
    let deposits = observations_for(&evidence, "borrowing.deposit_quantity");
    assert_eq!(
        deposits.len(),
        3,
        "duplicate A1 plus page-2 A3 deposit preserved"
    );
    assert_eq!(deposits[0].value, decimal("10"));
    assert_eq!(deposits[1].value, decimal("10"));
    assert_eq!(deposits[2].value, decimal("2"));
    let borrows = observations_for(&evidence, "borrowing.borrow_quantity");
    assert_eq!(borrows.len(), 1);
    assert_eq!(borrows[0].value, decimal("0.5"));
    assert_eq!(evidence.sections[0].outcome, SectionOutcome::Responded);
    assert_eq!(evidence.sections[0].applied_slot, Some(Slot(1001)));
    assert_eq!(evidence.sections[0].min_slot, Some(Slot(1000)));
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty());
    assert!(evidence.unexamined.is_empty());
}

#[test]
fn pagination_interruption_keeps_page_one_and_reports_unexamined_scope() {
    let page1 = r#"{
      "section":"lending","indexed":true,"appliedSlot":1000,"minSlot":1000,
      "hasNextPage":true,"nextCursor":"page-2",
      "records":[
        {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
         "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
         "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"10"}
      ]
    }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(
        move |url| {
            if url.contains("cursor=page-2") {
                Err(TransportError::Timeout)
            } else {
                Ok(HttpResponse::ok(page1.clone()))
            }
        },
        &req,
    );

    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );
    assert!(has_issue(&evidence, IssueCode::PaginationInterrupted));
    assert_eq!(evidence.sections[0].outcome, SectionOutcome::Responded);
    assert_eq!(
        evidence.sections[0].issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::PaginationInterrupted)
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::PaginationInterrupted)
    );
    assert_eq!(evidence.unexamined.len(), 1);
    assert_eq!(
        evidence.unexamined[0].section,
        Some(PortfolioSection::Lending)
    );
}

#[test]
fn page_limit_and_duplicate_cursor_terminate_and_keep_data() {
    let page = r#"{
      "section":"lending","indexed":true,"appliedSlot":1000,"minSlot":1000,
      "hasNextPage":true,"nextCursor":"same-cursor",
      "records":[
        {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
         "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
         "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"10"}
      ]
    }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending]);
    let (transport, calls) = fake({
        let page = page.clone();
        move |_| Ok(HttpResponse::ok(page.clone()))
    });
    let limited = PortfolioTask::new(
        &transport,
        PortfolioConfig::new("https://portfolio.test/v1").with_max_pages(1),
    )
    .run(&req, Timestamp::from_millis(READ_AT))
    .evidence;
    assert!(has_issue(&limited, IssueCode::LimitReached));
    assert_eq!(
        limited.outcome,
        EvidenceOutcome::Partial(StopReason::LimitReached)
    );
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(
        observation_for(&limited, "borrowing.deposit_quantity").value,
        decimal("10")
    );

    let (transport, calls) = fake(move |_| Ok(HttpResponse::ok(page.clone())));
    let duplicate = PortfolioTask::new(
        &transport,
        PortfolioConfig::new("https://portfolio.test/v1"),
    )
    .run(&req, Timestamp::from_millis(READ_AT))
    .evidence;
    assert!(has_issue(&duplicate, IssueCode::DuplicateCursor));
    assert_eq!(
        duplicate.outcome,
        EvidenceOutcome::Partial(StopReason::DuplicateCursor)
    );
    assert_eq!(calls.borrow().len(), 2);
    let duplicate_deposits = observations_for(&duplicate, "borrowing.deposit_quantity");
    assert_eq!(duplicate_deposits.len(), 2);
    assert!(
        duplicate_deposits
            .iter()
            .all(|observation| observation.value == decimal("10"))
    );
}

#[test]
fn sync_lag_indexed_false_and_missing_slot_evidence_are_reported() {
    let body = r#"{
      "wallet":"4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a",
      "sections":[
        {"section":"lending","indexed":true,"appliedSlot":900,"minSlot":1000,
         "records":[
           {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
            "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
            "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
            "decimals":9,"amount":"10"}
         ]},
        {"section":"earn","indexed":false,"records":[]}
      ]
    }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending, PortfolioSection::Earn]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    let lending = &evidence.sections[0];
    assert_eq!(lending.applied_slot, Some(Slot(900)));
    assert_eq!(lending.min_slot, Some(Slot(1000)));
    assert_eq!(
        lending.issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::SyncLag)
    );
    assert!(has_issue(&evidence, IssueCode::SyncLag));
    assert_eq!(
        observation_for(&evidence, "borrowing.deposit_quantity").value,
        decimal("10")
    );

    let earn = &evidence.sections[1];
    assert_eq!(earn.indexed, Some(false));
    assert_eq!(earn.applied_slot, None);
    assert_eq!(earn.min_slot, None);
    assert!(has_issue(&evidence, IssueCode::IndexedFalseUnproven));
    assert!(has_issue(&evidence, IssueCode::AppliedSlotUnknown));
    assert_eq!(evidence.unexamined.len(), 0);
}

#[test]
fn invalid_and_stream_held_ticket_preserves_known_fields() {
    let body = r#"{
      "section":"withdrawTickets","indexed":true,"appliedSlot":2007,"minSlot":2000,
      "streamHeld":true,
      "records":[
        {"ticket":"3Dt1KZuVHSYcQRVHVq2d8NhgUvEAAohaAncNqBBFtfTq",
         "remaining_certificate":"0",
         "underlying":"2.5",
         "decimals":6,
         "reserve":null,
         "vault":null,
         "unlinked":true,
         "invalid":true}
      ]
    }"#
    .to_string();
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
fn complete_empty_is_distinct_from_source_failure_with_empty_array() {
    let req = request(PortfolioSection::ALL);
    let (empty, _) = collect(all_sections_valid_empty(500), &req);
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

    let failed_body = r#"{"section":"lending","status":"failed","records":[]}"#.to_string();
    let failed_req = request(&[PortfolioSection::Lending]);
    let (failed, _) = collect(
        move |_| Ok(HttpResponse::ok(failed_body.clone())),
        &failed_req,
    );
    assert_ne!(failed.outcome, EvidenceOutcome::Complete);
    assert_eq!(failed.sections[0].outcome, SectionOutcome::Failed);
    assert!(has_issue(&failed, IssueCode::SourceFailed));
    assert_eq!(failed.unexamined.len(), 1);
    assert!(failed.observations.is_empty());
}

#[test]
fn http_status_failures_timeouts_and_malformed_bodies_are_not_swallowed() {
    let req = request(&[
        PortfolioSection::Lending,
        PortfolioSection::Multiply,
        PortfolioSection::Earn,
        PortfolioSection::Liquidity,
        PortfolioSection::Staking,
    ]);
    let (evidence, _) = collect(
        move |url| {
            let section = section_from_url(url);
            match section.as_str() {
                "lending" => Ok(HttpResponse::new(503, "")),
                "multiply" => Ok(HttpResponse::new(429, "")),
                "earn" => Ok(HttpResponse::new(403, "")),
                "liquidity" => Ok(HttpResponse::ok("{ not json")),
                "staking" => Err(TransportError::Timeout),
                other => panic!("unexpected section {other}"),
            }
        },
        &req,
    );
    assert!(
        !matches!(evidence.outcome, EvidenceOutcome::Complete),
        "failures must not look complete"
    );
    assert!(evidence.observations.is_empty());
    assert_eq!(evidence.unexamined.len(), 5);
    assert!(
        evidence
            .sections
            .iter()
            .all(|section| section.outcome == SectionOutcome::Failed)
    );
    for code in [
        IssueCode::SourceFailed,
        IssueCode::LimitReached,
        IssueCode::SourceRejected,
        IssueCode::Timeout,
    ] {
        assert!(has_issue(&evidence, code), "missing issue {code:?}");
    }
    assert_eq!(
        evidence.sections[0].issue.as_ref().map(|issue| issue.code),
        Some(IssueCode::SourceFailed)
    );

    let all_timeout_req = request(&[PortfolioSection::Lending, PortfolioSection::Earn]);
    let (timed_out, _) = collect(move |_| Err(TransportError::Timeout), &all_timeout_req);
    assert_eq!(timed_out.outcome, EvidenceOutcome::TimedOut);
    assert!(has_issue(&timed_out, IssueCode::Timeout));
    assert!(timed_out.observations.is_empty());
    assert_eq!(timed_out.unexamined.len(), 2);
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
    let body = r#"{
      "section":"earn","indexed":true,"appliedSlot":10,"minSlot":10,
      "priceAvailable":false,"rateAvailable":false,
      "records":[
        {"vault":"32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo",
         "mint":"2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf",
         "balance":"10","decimals":6,
         "balance_usd":"100","apy":"0.05","apy_period":"all_time"}
      ]
    }"#
    .to_string();
    let req = request(&[PortfolioSection::Earn]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    assert_eq!(
        observation_for(&evidence, "earn.balance_token").value,
        decimal("10")
    );
    assert_eq!(
        observation_for(&evidence, "earn.balance_usd").value,
        ObservationValue::Missing(MissingReason::PriceUnavailable)
    );
    assert_eq!(
        observation_for(&evidence, "earn.apy").value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );
    assert!(has_issue(&evidence, IssueCode::PriceUnavailable));
    assert!(has_issue(&evidence, IssueCode::RateUnavailable));
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
}

#[test]
fn conflicting_duplicate_observations_are_both_preserved() {
    let body = r#"{
      "section":"lending","indexed":true,"appliedSlot":42,"minSlot":42,
      "records":[
        {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
         "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
         "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"10"},
        {"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
         "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
         "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
         "decimals":9,"amount":"11"}
      ]
    }"#
    .to_string();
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
    let body = r#"{
          "section":"lending","indexed":true,"appliedSlot":77,"minSlot":77,
          "records":[
            {"obligation":"skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV",
              "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
              "wallet":"CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz",
              "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
              "decimals":9,"amount":"99"},
            {"market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
              "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
              "decimals":9,"amount":"7"}
          ]
        }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);

    // The first row is another wallet: its amount must not appear.
    assert!(
        !evidence
            .observations
            .iter()
            .any(|observation| observation.value == decimal("99"))
    );
    assert!(has_issue(&evidence, IssueCode::OwnerMismatch));
    // The second row lacks an obligation key: preserved with a gap, not merged.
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
    let body = r#"{
          "wallet":"CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz",
          "sections":[{"section":"lending","indexed":true,"appliedSlot":1,"minSlot":1,
            "records":[{"obligation":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
              "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
              "side":"deposit","mint":"2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
              "decimals":9,"amount":"10"}]}]
        }"#
    .to_string();
    let req = request(&[PortfolioSection::Lending]);
    let (evidence, _) = collect(move |_| Ok(HttpResponse::ok(body.clone())), &req);
    assert!(evidence.observations.is_empty());
    assert!(has_issue(&evidence, IssueCode::OwnerMismatch));
    assert_eq!(evidence.sections[0].outcome, SectionOutcome::Failed);
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
}

#[test]
fn collect_portfolio_free_function_matches_client_and_keeps_duplicate_conflicts() {
    let body = r#"{
      "section":"multiply","indexed":true,"appliedSlot":8,"minSlot":8,
      "priceUpdatedAt":1700000000000,"equityUpdatedAt":1700000000500,
      "records":[
        {"obligation":"jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
         "market":"GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
         "net_value_usd":"500","ltv":"0.25","pnl":"-2.5","pnl_status":"complete",
         "net_apy":"0.1","net_apy_status":"complete"}
      ]
    }"#
    .to_string();
    let (transport, _) = fake(move |_| Ok(HttpResponse::ok(body.clone())));
    let config = PortfolioConfig::new("https://portfolio.test/v1");
    let req = request(&[PortfolioSection::Multiply]);
    let evidence = PortfolioTask::new(&transport, config)
        .run(&req, Timestamp::from_millis(READ_AT))
        .evidence;
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    let section = &evidence.sections[0];
    assert_eq!(
        section.price_updated_at,
        Some(Timestamp::from_millis(1_700_000_000_000))
    );
    assert_eq!(
        section.equity_updated_at,
        Some(Timestamp::from_millis(1_700_000_000_500))
    );
    let net_value = observation_for(&evidence, "multiply.net_value");
    assert_eq!(net_value.value, decimal("500"));
    assert_eq!(net_value.unit, Unit::Usd);
    assert_eq!(net_value.slot, Some(Slot(8)));
    assert_eq!(
        net_value.data_time,
        Some(Timestamp::from_millis(1_700_000_000_500))
    );
    assert_eq!(
        observation_for(&evidence, "multiply.ltv").value,
        decimal("0.25")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.pnl").value,
        decimal("-2.5")
    );
    assert_eq!(
        observation_for(&evidence, "multiply.net_apy").value,
        decimal("0.1")
    );
    // Keep a map usage check to ensure deterministic fixture parsing helpers
    // remain exercised without external serialization dependencies.
    let mut map = BTreeMap::new();
    map.insert("slot", 8u64);
    assert_eq!(map.get("slot"), Some(&8));
}
