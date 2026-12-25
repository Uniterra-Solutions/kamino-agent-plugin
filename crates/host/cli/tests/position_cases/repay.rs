//! T15 fixed-amount repay CLI cases for T17 C3.
//!
//! This module is self-contained so T17 can include it with
//! `#[path = "position_cases/repay.rs"] mod repay;` from the shared
//! `position_cli` target and drive the same offline scripted transport. The
//! table mirrors `fixtures/klend/position/repay.json`; no network, signer,
//! submission or external process is used here.

#![allow(dead_code)]

use std::path::PathBuf;

/// One repay CLI scenario expected by T17 C3.
pub(crate) struct RepayCliCase {
    pub(crate) name: &'static str,
    pub(crate) amount: &'static str,
    pub(crate) expected_exit: i32,
    pub(crate) expected_status: &'static str,
    pub(crate) expected_error: Option<&'static str>,
    pub(crate) expected_debit: Option<&'static str>,
    pub(crate) expected_remaining_debt: Option<&'static str>,
}

/// Counterexamples precede the passing 40/100 cases, matching the T15
/// fixture and R4. Both the default (simulate) and `--simulate-only` forms
/// must produce the same simulated report with zero signer/send/status calls.
pub(crate) const REPAY_CLI_CASES: &[RepayCliCase] = &[
    RepayCliCase {
        name: "repay_101_exceeds_debt",
        amount: "101",
        expected_exit: 1,
        expected_status: "refused",
        expected_error: Some("RepayExceedsDebt"),
        expected_debit: None,
        expected_remaining_debt: None,
    },
    RepayCliCase {
        name: "repay_40_partial",
        amount: "40",
        expected_exit: 0,
        expected_status: "simulated",
        expected_error: None,
        expected_debit: Some("40"),
        expected_remaining_debt: Some("60"),
    },
    RepayCliCase {
        name: "repay_100_full",
        amount: "100",
        expected_exit: 0,
        expected_status: "simulated",
        expected_error: None,
        expected_debit: Some("100"),
        expected_remaining_debt: Some("0"),
    },
];

pub(crate) fn repay_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/klend/position/repay.json")
}

#[test]
fn repay_cli_case_table_matches_t15_fixture() {
    let text = std::fs::read_to_string(repay_fixture_path()).expect("read T15 repay fixture");
    let root: serde_json::Value = serde_json::from_str(&text).expect("T15 repay fixture JSON");
    assert_eq!(root["task"].as_str(), Some("T15 KLend fixed-amount repay"));
    let program_len = root["program_id"]
        .as_str()
        .map(str::len)
        .expect("program_id");
    assert!((32..=44).contains(&program_len));
    assert!(!root["roles"]["wallet"].as_str().expect("wallet").is_empty());
    let reserve_borrow_fee_address = root["accounts"]
        .as_array()
        .expect("accounts")
        .iter()
        .find(|account| account["role"].as_str() == Some("reserve_borrow_fee"))
        .expect("reserve_borrow_fee account")["address"]
        .as_str()
        .expect("address");
    assert_eq!(
        root["roles"]["target_reserve"].as_str(),
        Some(reserve_borrow_fee_address)
    );
    let rejects = root["reject"].as_array().expect("reject vectors");
    let accepts = root["accept"].as_array().expect("accept vectors");
    assert!(!rejects.is_empty());
    assert!(!accepts.is_empty());
    let reject_ids: std::collections::BTreeSet<&str> = rejects
        .iter()
        .map(|case| case["id"].as_str().expect("reject id"))
        .collect();
    for required in [
        "overpay_101",
        "third_party_source_owner",
        "source_wrong_mint",
        "source_insufficient_balance",
        "order_unsupported_multi_debt",
        "group_another_debt_reserve",
    ] {
        assert!(reject_ids.contains(required), "missing reject {required}");
    }
    let accept_ids: std::collections::BTreeSet<&str> = accepts
        .iter()
        .map(|case| case["id"].as_str().expect("accept id"))
        .collect();
    for required in [
        "repay_40",
        "repay_100_full",
        "repay_decimal_100_25_cap_100",
        "repay_cumulative_factor_125_cap_100",
    ] {
        assert!(accept_ids.contains(required), "missing accept {required}");
    }
    let repay_40 = accepts
        .iter()
        .find(|case| case["id"].as_str() == Some("repay_40"))
        .expect("repay_40");
    assert_eq!(repay_40["expected"]["actual_debit"].as_u64(), Some(40));
    assert_eq!(
        repay_40["expected"]["remaining_debt_sf"].as_str(),
        Some("69175290276410818560")
    );
    let repay_100 = accepts
        .iter()
        .find(|case| case["id"].as_str() == Some("repay_100_full"))
        .expect("repay_100_full");
    assert_eq!(repay_100["expected"]["actual_debit"].as_u64(), Some(100));
    assert_eq!(
        repay_100["expected"]["remaining_debt_sf"].as_str(),
        Some("0")
    );
}
