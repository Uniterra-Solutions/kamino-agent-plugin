//! T16 borrow CLI cases for T17 C4.
//!
//! This module is intentionally self-contained: T17 can include it from
//! `position_cli.rs` without adding a new public library surface. The cases
//! mirror `fixtures/klend/position/borrow.json` so the C4 CLI matrix can derive
//! its argv, expected quote/fee values and zero-signer assertions from one
//! source. Only offline parsing and fixture checks live here; the live
//! simulate-only/execute wiring belongs to T17.

#![allow(dead_code)]

use std::path::PathBuf;

use kamino_agent_data::contracts::OutputMode;
use kamino_agent_data::position::{PositionAction, PositionMode};
use kamino_agent_plugin_terminal::{PositionParseOutcome, parse_position_argv};

/// One borrow CLI case that C4 must run in default and `--simulate-only`
/// modes, text and JSON, with TTY/pipe and a missing signer socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BorrowCliCase {
    pub(crate) id: &'static str,
    pub(crate) net_liquidity: &'static str,
    pub(crate) gross_liquidity: &'static str,
    pub(crate) origination_fee: &'static str,
    pub(crate) protocol_fee: &'static str,
    pub(crate) referral_fee: &'static str,
    pub(crate) requires_ata_creation: bool,
}

/// All borrow accept cases from the T16 fixture. Each one is expected to
/// simulate successfully with zero signer connections, prompts, submissions
/// and status lookups in T17 C4.
pub(crate) const BORROW_ACCEPT_CASES: &[BorrowCliCase] = &[
    BorrowCliCase {
        id: "first_borrow_fee_vector",
        net_liquidity: "100000000",
        gross_liquidity: "103125000",
        origination_fee: "3125000",
        protocol_fee: "1562500",
        referral_fee: "1562500",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "half_fee_rounding",
        net_liquidity: "80",
        gross_liquidity: "83",
        origination_fee: "3",
        protocol_fee: "2",
        referral_fee: "1",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "minimum_fee",
        net_liquidity: "10",
        gross_liquidity: "11",
        origination_fee: "1",
        protocol_fee: "1",
        referral_fee: "0",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "zero_fee",
        net_liquidity: "100000000",
        gross_liquidity: "100000000",
        origination_fee: "0",
        protocol_fee: "0",
        referral_fee: "0",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "referral_100_percent",
        net_liquidity: "100000000",
        gross_liquidity: "103125000",
        origination_fee: "3125000",
        protocol_fee: "0",
        referral_fee: "3125000",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "no_referrer",
        net_liquidity: "100000000",
        gross_liquidity: "103125000",
        origination_fee: "3125000",
        protocol_fee: "3125000",
        referral_fee: "0",
        requires_ata_creation: false,
    },
    BorrowCliCase {
        id: "create_destination_ata",
        net_liquidity: "100000000",
        gross_liquidity: "103125000",
        origination_fee: "3125000",
        protocol_fee: "1562500",
        referral_fee: "1562500",
        requires_ata_creation: true,
    },
    BorrowCliCase {
        id: "add_to_existing_borrow",
        net_liquidity: "100000000",
        gross_liquidity: "103125000",
        origination_fee: "3125000",
        protocol_fee: "1562500",
        referral_fee: "1562500",
        requires_ata_creation: false,
    },
];

/// Reject cases from the T16 fixture that C4 should surface as non-zero
/// business failures without any signer, prompt, submission or status call.
pub(crate) const BORROW_REJECT_IDS: &[&str] = &[
    "market_borrow_disabled",
    "reserve_maturity_reached",
    "debt_term_reached",
    "missing_target_referrer_state",
    "no_empty_borrow_slot",
    "borrow_limit_exceeded",
    "outside_group_limit_exceeded",
    "gross_liquidity_insufficient",
    "utilization_equality_rejected",
    "debt_withdrawal_cap_reached",
    "fee_rate_100_percent",
    "net_1_fee_too_small",
    "over_allowed_value",
    "over_unhealthy_ltv",
    "no_collateral",
    "wrong_destination_owner",
    "wrong_destination_mint",
    "destination_failed_read",
    "missing_ata_no_rent",
    "quote_bounds_below",
    "unsupported_active_order",
    "permission_required",
    "missing_oracle_observation",
    "stale_oracle_price",
];

pub(crate) fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/klend/position/borrow.json")
}

pub(crate) fn fixture() -> serde_json::Value {
    let path = fixture_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).expect("valid borrow fixture JSON")
}

/// Build the canonical borrow argv for one fixture case. The caller appends
/// mode flags (`--simulate-only`) and `--json` as needed for the C4 matrix.
pub(crate) fn borrow_argv(case: &BorrowCliCase, json: bool, simulate_only: bool) -> Vec<String> {
    let fixture = fixture();
    let roles = &fixture["roles"];
    let mut argv = vec![
        "borrow".to_string(),
        "--market".to_string(),
        roles["market"].as_str().unwrap().to_string(),
        "--reserve".to_string(),
        roles["target_reserve"].as_str().unwrap().to_string(),
        "--obligation".to_string(),
        roles["obligation"].as_str().unwrap().to_string(),
        "--wallet".to_string(),
        roles["wallet"].as_str().unwrap().to_string(),
        "--liquidity-base-units".to_string(),
        case.net_liquidity.to_string(),
        "--rpc-url".to_string(),
        "https://rpc.position-borrow.invalid/rpc".to_string(),
    ];
    if simulate_only {
        argv.push("--simulate-only".to_string());
    }
    if json {
        argv.push("--json".to_string());
    }
    argv
}

#[test]
fn t16_borrow_cli_cases_match_fixture_and_parse_simulate_only() {
    let fixture = fixture();
    for case in BORROW_ACCEPT_CASES {
        let expected = &fixture["accept"][case.id];
        assert_eq!(
            expected["net_liquidity"].as_u64().unwrap().to_string(),
            case.net_liquidity,
            "{}",
            case.id
        );
        assert_eq!(
            expected["gross_liquidity"].as_u64().unwrap().to_string(),
            case.gross_liquidity,
            "{}",
            case.id
        );
        assert_eq!(
            expected["origination_fee_liquidity"]
                .as_u64()
                .unwrap()
                .to_string(),
            case.origination_fee,
            "{}",
            case.id
        );
        assert_eq!(
            expected["protocol_fee_liquidity"]
                .as_u64()
                .unwrap()
                .to_string(),
            case.protocol_fee,
            "{}",
            case.id
        );
        assert_eq!(
            expected["referral_fee_liquidity"]
                .as_u64()
                .unwrap()
                .to_string(),
            case.referral_fee,
            "{}",
            case.id
        );
        assert_eq!(
            expected["requires_ata_creation"].as_bool().unwrap(),
            case.requires_ata_creation,
            "{}",
            case.id
        );

        for (json, simulate_only) in [(false, false), (true, true), (true, false), (false, true)] {
            let argv = borrow_argv(case, json, simulate_only);
            let parsed = match parse_position_argv(&argv, None) {
                PositionParseOutcome::Parsed(parsed) => parsed,
                other => panic!("{}: expected parsed outcome, got {other:?}", case.id),
            };
            let request = parsed.request();
            assert_eq!(
                request.action(),
                PositionAction::borrow(case.net_liquidity.parse().unwrap()).unwrap(),
                "{}",
                case.id
            );
            assert_eq!(
                request.market().as_str(),
                fixture["roles"]["market"].as_str().unwrap()
            );
            assert_eq!(
                request.reserve().as_str(),
                fixture["roles"]["target_reserve"].as_str().unwrap()
            );
            assert_eq!(
                request.obligation().unwrap().as_str(),
                fixture["roles"]["obligation"].as_str().unwrap()
            );
            assert_eq!(
                request.wallet().unwrap().as_str(),
                fixture["roles"]["wallet"].as_str().unwrap()
            );
            assert_eq!(request.mode(), PositionMode::Simulate);
            assert_eq!(parsed.rpc_url(), "https://rpc.position-borrow.invalid/rpc");
            assert_eq!(
                parsed.output_mode(),
                if json {
                    OutputMode::Json
                } else {
                    OutputMode::Text
                }
            );
        }
    }

    let rejects = fixture["reject"].as_array().unwrap();
    for id in BORROW_REJECT_IDS {
        assert!(
            rejects.iter().any(|case| case["id"].as_str() == Some(*id)),
            "fixture is missing reject case {id}"
        );
    }
    assert!(fixture["accept"].as_object().unwrap().len() >= BORROW_ACCEPT_CASES.len());
}
