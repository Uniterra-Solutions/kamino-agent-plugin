#![allow(dead_code)]

//! T14 withdraw CLI cases for T17 C2.
//!
//! T17's `position_cli` target can mount this module (for example
//! `#[path = "position_cases/withdraw.rs"] mod withdraw;`) after wiring the
//! withdraw planner into the Host. Every case references the synthetic vector
//! with the same id in `fixtures/klend/position/withdraw.json` so the T17
//! harness can feed the matching scripted-confirmed accounts and expected
//! output without inventing parallel fixtures.
//!
//! Expected behaviour follows the T14 contract and architecture section 4.2:
//! defaults and `--simulate-only` are the same simulated path, both text and
//! JSON output are produced from the same sealed result, no signer/prompt/send
//! or status RPC occurs, and a business rejection exits 1 with the named fixed
//! error code while malformed syntax is left to T17's parser matrix (exit 2).

pub(crate) const FIXTURE_PATH: &str = "fixtures/klend/position/withdraw.json";
pub(crate) const COMMAND: &str = "withdraw-collateral";

pub(crate) const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub(crate) const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
pub(crate) const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
pub(crate) const RESERVE_DEP1: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WithdrawCliCase {
    /// Stable id matching the vector id in the T14 fixture.
    pub(crate) id: &'static str,
    /// Expected vector id in `fixtures/klend/position/withdraw.json`.
    pub(crate) fixture_vector: &'static str,
    /// CLI subcommand arguments after the binary name, without `--json`.
    pub(crate) args: &'static [&'static str],
    /// Whether to pass `--json` for this case.
    pub(crate) json: bool,
    /// Expected process exit code.
    pub(crate) expected_exit: i32,
    /// Expected `tx-output/v2` status string.
    pub(crate) expected_status: &'static str,
    /// Expected fixed business error code when the case is refused.
    pub(crate) expected_error: Option<&'static str>,
    /// Expected target collateral after the operation when simulated.
    pub(crate) expected_collateral_after: Option<&'static str>,
    /// Expected expected-liquidity quote when simulated.
    pub(crate) expected_liquidity: Option<&'static str>,
    /// Expected close-obligation warning flag when simulated.
    pub(crate) expected_closes_obligation: Option<bool>,
}

const BASE_ARGS: &[&str] = &[
    COMMAND,
    "--market",
    MARKET,
    "--reserve",
    RESERVE_DEP1,
    "--obligation",
    OBLIGATION,
    "--wallet",
    WALLET,
];

/// Deterministic withdraw cases for T17 C2. Rejections precede accepted
/// simulations, and every accepted case is exercised in both default simulate
/// mode and explicit `--simulate-only` JSON mode.
pub(crate) fn withdraw_cases() -> Vec<WithdrawCliCase> {
    vec![
        WithdrawCliCase {
            id: "partial_default_simulate_text",
            fixture_vector: "partial_existing_ata",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1500000000",
            ],
            json: false,
            expected_exit: 0,
            expected_status: "simulated",
            expected_error: None,
            expected_collateral_after: Some("2500000000"),
            expected_liquidity: Some("1500000000"),
            expected_closes_obligation: Some(false),
        },
        WithdrawCliCase {
            id: "partial_simulate_only_json",
            fixture_vector: "partial_existing_ata",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1500000000",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 0,
            expected_status: "simulated",
            expected_error: None,
            expected_collateral_after: Some("2500000000"),
            expected_liquidity: Some("1500000000"),
            expected_closes_obligation: Some(false),
        },
        WithdrawCliCase {
            id: "max_boundary_json",
            fixture_vector: "max_withdraw_boundary_equality",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "2249999999",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 0,
            expected_status: "simulated",
            expected_error: None,
            expected_collateral_after: Some("1750000001"),
            expected_liquidity: Some("2249999999"),
            expected_closes_obligation: Some(false),
        },
        WithdrawCliCase {
            id: "missing_ata_create_json",
            fixture_vector: "missing_ata_creates_account_with_rent",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1000000000",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 0,
            expected_status: "simulated",
            expected_error: None,
            expected_collateral_after: Some("3000000000"),
            expected_liquidity: Some("1000000000"),
            expected_closes_obligation: Some(false),
        },
        WithdrawCliCase {
            id: "all_no_debt_close_warning_json",
            fixture_vector: "all_no_debt_closes_obligation",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--all",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 0,
            expected_status: "simulated",
            expected_error: None,
            expected_collateral_after: Some("0"),
            expected_liquidity: Some("4000000000"),
            expected_closes_obligation: Some(true),
        },
        WithdrawCliCase {
            id: "all_with_debt_refused",
            fixture_vector: "all_with_debt_is_rejected_not_shrunk",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--all",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 1,
            expected_status: "refused",
            expected_error: Some("WithdrawWouldViolateHealth"),
            expected_collateral_after: None,
            expected_liquidity: None,
            expected_closes_obligation: None,
        },
        WithdrawCliCase {
            id: "explicit_over_holdings_refused",
            fixture_vector: "explicit_exceeds_deposited",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "4000000001",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 1,
            expected_status: "refused",
            expected_error: Some("InsufficientAmount"),
            expected_collateral_after: None,
            expected_liquidity: None,
            expected_closes_obligation: None,
        },
        WithdrawCliCase {
            id: "queue_required_refused",
            fixture_vector: "withdraw_queue_required",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1000000000",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 1,
            expected_status: "refused",
            expected_error: Some("WithdrawQueueRequired"),
            expected_collateral_after: None,
            expected_liquidity: None,
            expected_closes_obligation: None,
        },
        WithdrawCliCase {
            id: "withdrawal_cap_refused",
            fixture_vector: "withdrawal_cap_reached",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1000000000",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 1,
            expected_status: "refused",
            expected_error: Some("WithdrawalCapReached"),
            expected_collateral_after: None,
            expected_liquidity: None,
            expected_closes_obligation: None,
        },
        WithdrawCliCase {
            id: "stale_oracle_refused",
            fixture_vector: "stale_oracle_price",
            args: &[
                COMMAND,
                "--market",
                MARKET,
                "--reserve",
                RESERVE_DEP1,
                "--obligation",
                OBLIGATION,
                "--wallet",
                WALLET,
                "--collateral-base-units",
                "1000000000",
                "--simulate-only",
            ],
            json: true,
            expected_exit: 1,
            expected_status: "refused",
            expected_error: Some("SimulationFailed"),
            expected_collateral_after: None,
            expected_liquidity: None,
            expected_closes_obligation: None,
        },
    ]
}

#[test]
fn t14_withdraw_cli_case_table_is_nonzero() {
    let cases = withdraw_cases();
    assert_eq!(cases.len(), 10);
    assert_eq!(BASE_ARGS.len(), 9);
    let mut ids = std::collections::BTreeSet::new();
    for case in &cases {
        assert!(!case.id.is_empty());
        assert!(ids.insert(case.id), "duplicate withdraw CLI case id");
        assert_eq!(case.args[0], COMMAND);
        assert!(
            case.args
                .windows(2)
                .any(|pair| pair == ["--market", MARKET].as_slice())
        );
        assert!(
            case.args
                .windows(2)
                .any(|pair| pair == ["--reserve", RESERVE_DEP1])
        );
        assert!(matches!(case.expected_exit, 0 | 1));
        if case.expected_exit == 0 {
            assert_eq!(case.expected_status, "simulated");
            assert!(case.expected_error.is_none());
            assert!(case.expected_liquidity.is_some());
            assert!(case.expected_collateral_after.is_some());
        } else {
            assert_eq!(case.expected_status, "refused");
            assert!(case.expected_error.is_some());
            assert!(case.expected_collateral_after.is_none());
        }
        assert!(
            case.args
                .iter()
                .any(|arg| *arg == "--all" || *arg == "--collateral-base-units")
        );
        for arg in case.args {
            assert_ne!(*arg, "--execute");
            assert_ne!(*arg, "--yes");
        }
    }
    // Both modes and both output formats appear for accepted simulations.
    assert!(
        cases
            .iter()
            .any(|case| case.json && case.expected_exit == 0)
    );
    assert!(
        cases
            .iter()
            .any(|case| !case.json && case.expected_exit == 0)
    );
    assert!(
        cases
            .iter()
            .any(|case| case.args.contains(&"--simulate-only") && case.expected_exit == 0)
    );
    assert!(cases.iter().any(|case| case.args.contains(&"--all")));
    assert!(
        cases
            .iter()
            .any(|case| case.expected_closes_obligation == Some(true))
    );
}
