//! Position-management CLI grammar, modes, single endpoint and exit-code
//! contract matrices (R6-R9, R15 input/output routing).

use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{
    POSITION_POLICY_VERSION, PositionAction, PositionAmount, PositionError, PositionFieldReason,
    PositionMode, PositionReport, PositionReportVariant, PositionRequest, PositionTaskResult,
    PositionUnit, WithdrawAmount,
};
use uniclaviger_data::shapes::Network;
use uniclaviger_data::write::{ConfirmationDigest, PolicyVersion};
use uniclaviger_terminal::{
    ParsedPositionCommand, PositionParseOutcome, PositionReportProjectionTask, PositionSyntaxError,
    RootCommand, RootHelpTopic, RootParseOutcome, parse_position_argv, parse_root_argv,
    position_help_text, position_report_exit_code, show_help, show_version,
};

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const OTHER_WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const DEFAULT_RPC: &str = "https://api.mainnet-beta.solana.com";
const DIGEST_LOWER: &str = "abababababababababababababababababababababababababababababababab";
const DIGEST_UPPER: &str = "ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB";

fn parse(argv: &[&str], env_rpc_url: Option<&str>) -> PositionParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    parse_position_argv(&owned, env_rpc_url, None)
}

fn parsed(outcome: PositionParseOutcome) -> ParsedPositionCommand {
    match outcome {
        PositionParseOutcome::Parsed(parsed) => parsed,
        other => panic!("expected parsed position command, got {other:?}"),
    }
}

fn syntax(outcome: PositionParseOutcome) -> PositionSyntaxError {
    match outcome {
        PositionParseOutcome::Syntax(error) => {
            assert_eq!(error.exit_code(), 2);
            assert_eq!(error.message(), error.to_string());
            error
        }
        other => panic!("expected syntax error, got {other:?}"),
    }
}

fn base_argv(command: &str) -> Vec<String> {
    match command {
        "deposit-collateral" | "repay" | "borrow" => vec![
            command.to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            RESERVE.to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
        ],
        "withdraw-collateral" => vec![
            command.to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            RESERVE.to_string(),
            "--collateral-base-units".to_string(),
            "50".to_string(),
        ],
        _ => panic!("unknown command"),
    }
}

fn parse_owned(argv: &[String], env_rpc_url: Option<&str>) -> PositionParseOutcome {
    parse_position_argv(argv, env_rpc_url, None)
}

fn parse_owned_with_signer_env(
    argv: &[String],
    env_rpc_url: Option<&str>,
    env_signer_socket: Option<&str>,
) -> PositionParseOutcome {
    parse_position_argv(argv, env_rpc_url, env_signer_socket)
}

fn with_extra(command: &str, extra: &[&str]) -> Vec<String> {
    let mut argv = base_argv(command);
    argv.extend(extra.iter().map(|value| value.to_string()));
    argv
}

fn request_json(request: &PositionRequest) -> serde_json::Value {
    serde_json::to_value(request).unwrap()
}

#[test]
fn four_commands_parse_into_checked_requests_and_default_simulate_mode() {
    // deposit-collateral with explicit wallet/obligation and JSON output.
    let deposit = parsed(parse(
        &[
            "deposit-collateral",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--wallet",
            WALLET,
            "--obligation",
            OBLIGATION,
            "--json",
        ],
        None,
    ));
    assert_eq!(
        deposit.request().action(),
        PositionAction::deposit(40).unwrap()
    );
    assert_eq!(deposit.request().wallet().unwrap().as_str(), WALLET);
    assert_eq!(deposit.request().obligation().unwrap().as_str(), OBLIGATION);
    assert_eq!(deposit.request().market().as_str(), MARKET);
    assert_eq!(deposit.request().reserve().as_str(), RESERVE);
    assert_eq!(deposit.request().scope().network, Network::MainnetBeta);
    assert_eq!(deposit.request().scope().config_id.0, "default");
    assert_eq!(deposit.request().mode(), PositionMode::Simulate);
    assert_eq!(deposit.output_mode(), OutputMode::Json);
    assert_eq!(deposit.rpc_url(), DEFAULT_RPC);
    assert_eq!(
        parse_owned(&base_argv("deposit-collateral"), None).exit_code(),
        0
    );
    let debug = format!("{deposit:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains(DEFAULT_RPC));

    // withdraw-collateral explicit cToken amount.
    let withdraw = parsed(parse(
        &[
            "withdraw-collateral",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--collateral-base-units",
            "50",
            "--wallet",
            WALLET,
        ],
        None,
    ));
    assert_eq!(
        withdraw.request().action(),
        PositionAction::withdraw_collateral(50).unwrap()
    );
    assert_eq!(withdraw.output_mode(), OutputMode::Text);
    assert_eq!(withdraw.request().mode(), PositionMode::Simulate);

    // withdraw-collateral --all is the only --all form.
    let withdraw_all = parsed(parse(
        &[
            "withdraw-collateral",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--all",
        ],
        None,
    ));
    assert_eq!(
        withdraw_all.request().action(),
        PositionAction::withdraw_all()
    );
    assert!(withdraw_all.request().wallet().is_none());
    assert!(withdraw_all.request().obligation().is_none());

    // repay and borrow use liquidity base units.
    let repay = parsed(parse_owned(&base_argv("repay"), None));
    assert_eq!(repay.request().action(), PositionAction::repay(40).unwrap());
    let borrow = parsed(parse(
        &[
            "borrow",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "100",
            "--wallet",
            OTHER_WALLET,
        ],
        None,
    ));
    assert_eq!(
        borrow.request().action(),
        PositionAction::borrow(100).unwrap()
    );
    assert_eq!(borrow.request().wallet().unwrap().as_str(), OTHER_WALLET);
    assert_eq!(borrow.request().mode(), PositionMode::Simulate);
    assert_eq!(borrow.output_mode(), OutputMode::Text);
}

#[test]
fn help_covers_four_commands_mode_execution_privacy_and_rpc_visibility() {
    for argv in [
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec!["deposit-collateral", "--help"],
        vec!["withdraw-collateral", "-h"],
        vec!["repay", "--help"],
        vec!["borrow", "--help"],
    ] {
        let outcome = parse(&argv, Some("https://env.example/rpc"));
        assert_eq!(outcome, PositionParseOutcome::Help);
        assert_eq!(outcome.exit_code(), 0);
    }
    let help = position_help_text();
    for required in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
        "--simulate-only",
        "--execute --confirm-digest <64 hex>",
        "never signs or sends",
        "RPC endpoint sees your",
        "public wallet address and transaction intent",
        "https://api.mainnet-beta.solana.com",
        "only mainnet-beta is supported",
        "--yes",
        "no\n  flag that skips simulation",
    ] {
        assert!(
            help.contains(required.replace("\\n", "\n").as_str()),
            "help missing {required}"
        );
    }
    assert!(!help.to_ascii_lowercase().contains("private key material"));

    // Missing command is a stderr-only syntax error with exit 2.
    let outcome = parse(&[], None);
    assert_eq!(outcome.exit_code(), 2);
    assert_eq!(syntax(outcome).message(), "missing command");
}

#[test]
fn mode_matrix_default_and_simulate_only_match_and_execute_requires_exact_pair() {
    let default = parsed(parse_owned(&base_argv("repay"), None));
    let simulate = parsed(parse_owned(
        &with_extra("repay", &["--simulate-only"]),
        None,
    ));
    assert_eq!(default.request().mode(), PositionMode::Simulate);
    assert_eq!(simulate.request().mode(), PositionMode::Simulate);
    assert_eq!(default, simulate);
    assert!(matches!(default.request().mode(), PositionMode::Simulate));

    let lower = parsed(parse_owned(
        &with_extra("repay", &["--execute", "--confirm-digest", DIGEST_LOWER]),
        None,
    ));
    let upper = parsed(parse_owned(
        &with_extra("repay", &["--confirm-digest", DIGEST_UPPER, "--execute"]),
        None,
    ));
    assert_eq!(
        lower.request().mode(),
        PositionMode::Execute(ConfirmationDigest::parse_hex(DIGEST_LOWER).unwrap())
    );
    assert_eq!(
        upper.request().mode(),
        PositionMode::Execute(ConfirmationDigest::parse_hex(DIGEST_UPPER).unwrap())
    );
    let lower_digest = match lower.request().mode() {
        PositionMode::Execute(digest) => digest,
        PositionMode::Simulate => panic!("expected execute mode"),
    };
    let upper_digest = match upper.request().mode() {
        PositionMode::Execute(digest) => digest,
        PositionMode::Simulate => panic!("expected execute mode"),
    };
    assert_eq!(lower_digest.bytes(), upper_digest.bytes());
    assert_eq!(lower_digest.to_hex(), "ab".repeat(32));

    let short = DIGEST_LOWER[..63].to_string();
    let long = format!("{DIGEST_LOWER}a");
    let prefixed = format!("0x{DIGEST_LOWER}");
    let bad_hex = format!("{}g", &DIGEST_LOWER[..63]);
    let leading_space = format!(" {DIGEST_LOWER}");
    let trailing_space = format!("{DIGEST_LOWER} ");
    let rejected: Vec<Vec<String>> = vec![
        vec!["--execute".into()],
        vec!["--confirm-digest".into(), DIGEST_LOWER.into()],
        vec![
            "--simulate-only".into(),
            "--execute".into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
        ],
        vec!["--simulate-only".into(), "--execute".into()],
        vec![
            "--simulate-only".into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
        ],
        vec![
            "--execute".into(),
            "--execute".into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
        ],
        vec![
            "--execute".into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
        ],
        vec!["--simulate-only".into(), "--simulate-only".into()],
        vec!["--yes".into()],
        vec!["-y".into()],
        vec!["--skip-simulate".into()],
        vec!["--no-simulate".into()],
        vec!["--skip-preflight".into()],
        vec!["--force".into()],
        vec!["--send".into()],
        vec!["--execute".into(), "--confirm-digest".into()],
        vec!["--execute".into(), "--confirm-digest".into(), "".into()],
        vec!["--execute".into(), "--confirm-digest".into(), short],
        vec!["--execute".into(), "--confirm-digest".into(), long],
        vec!["--execute".into(), "--confirm-digest".into(), prefixed],
        vec!["--execute".into(), "--confirm-digest".into(), bad_hex],
        vec!["--execute".into(), "--confirm-digest".into(), leading_space],
        vec![
            "--execute".into(),
            "--confirm-digest".into(),
            trailing_space,
        ],
    ];
    for extra in rejected {
        let mut argv = base_argv("repay");
        argv.extend(extra.iter().cloned());
        let outcome = parse_owned(&argv, None);
        assert_eq!(
            outcome.exit_code(),
            2,
            "expected syntax rejection for {extra:?}"
        );
        let error = syntax(outcome);
        let message = error.message();
        assert!(!message.contains("abab"));
        assert!(!message.contains("0x"));
        assert!(!message.contains("secret"));
        assert!(!message.is_empty());
    }
}

#[test]
fn input_matrix_rejects_missing_wrong_unit_mutual_exclusion_and_unknown_options() {
    let rejected: Vec<Vec<String>> = vec![
        // Command-specific amount units and required values.
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--collateral-base-units".into(),
            "50".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--all".into(),
        ],
        vec![
            "withdraw-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
        ],
        vec![
            "withdraw-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--collateral-base-units".into(),
            "50".into(),
        ],
        vec![
            "withdraw-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--collateral-base-units".into(),
            "50".into(),
            "--all".into(),
        ],
        vec![
            "repay".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
        ],
        vec![
            "repay".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--all".into(),
        ],
        vec![
            "repay".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--collateral-base-units".into(),
            "50".into(),
        ],
        vec![
            "borrow".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
        ],
        vec![
            "borrow".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--all".into(),
        ],
        vec![
            "borrow".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--collateral-base-units".into(),
            "50".into(),
        ],
        // Missing required target flags.
        vec![
            "deposit-collateral".into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--liquidity-base-units".into(),
            "40".into(),
        ],
        // Missing option values.
        vec!["deposit-collateral".into(), "--market".into()],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--wallet".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--obligation".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--rpc-url".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--config".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--network".into(),
        ],
        // Duplicate flags.
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--json".into(),
            "--json".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--wallet".into(),
            WALLET.into(),
            "--wallet".into(),
            OTHER_WALLET.into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--rpc-url".into(),
            "https://a.example".into(),
            "--rpc-url".into(),
            "https://b.example".into(),
        ],
        vec![
            "withdraw-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--all".into(),
            "--all".into(),
        ],
        // Unknown options, positional junk and non-position commands including reads.
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--bogus".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "extra".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--signer-socket".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--signer-socket".into(),
            "relative.sock".into(),
        ],
        vec![
            "deposit-collateral".into(),
            "--market".into(),
            MARKET.into(),
            "--reserve".into(),
            RESERVE.into(),
            "--liquidity-base-units".into(),
            "40".into(),
            "--signer-socket".into(),
            "/tmp/first.sock".into(),
            "--signer-socket".into(),
            "/tmp/second.sock".into(),
        ],
        vec!["transfer".into()],
        vec!["--config".into(), "".into()],
        vec!["--version".into()],
        vec!["version".into()],
    ];
    for argv in rejected {
        let outcome = parse_owned(&argv, None);
        assert_eq!(outcome.exit_code(), 2, "expected rejection for {argv:?}");
        let error = syntax(outcome);
        assert!(!error.message().is_empty());
        assert!(!error.message().contains(MARKET));
        assert!(!error.message().contains(WALLET));
    }

    // The terminal parser owns the shared execute-only signer socket flag
    // syntax, path validation and execute-only environment resolution. A
    // syntactically valid path on a simulate command parses but exposes no
    // signer socket; execute exposes the flag, then a trimmed environment
    // candidate, while an invalid execute environment path is a syntax error.
    let signer_argv = with_extra("deposit-collateral", &["--signer-socket", "/tmp/socket"]);
    let signer_parsed = parsed(parse_owned_with_signer_env(
        &signer_argv,
        None,
        Some("relative-ignored-in-simulate.sock"),
    ));
    assert_eq!(signer_parsed.signer_socket(), None);

    let execute_signer_argv = with_extra(
        "deposit-collateral",
        &[
            "--execute",
            "--confirm-digest",
            DIGEST_LOWER,
            "--signer-socket",
            "/tmp/flag.sock",
        ],
    );
    let execute_signer_parsed = parsed(parse_owned_with_signer_env(
        &execute_signer_argv,
        None,
        Some("relative-ignored-because-flag-wins.sock"),
    ));
    assert_eq!(
        execute_signer_parsed.signer_socket().unwrap().as_str(),
        "/tmp/flag.sock"
    );
    let execute_env_argv = with_extra(
        "deposit-collateral",
        &["--execute", "--confirm-digest", DIGEST_LOWER],
    );
    let execute_env_parsed = parsed(parse_owned_with_signer_env(
        &execute_env_argv,
        None,
        Some("  /tmp/env.sock  "),
    ));
    assert_eq!(
        execute_env_parsed.signer_socket().unwrap().as_str(),
        "/tmp/env.sock"
    );
    let invalid_env =
        parse_owned_with_signer_env(&execute_env_argv, None, Some("relative-env.sock"));
    assert_eq!(syntax(invalid_env).message(), "invalid signer socket path");

    // Read-only commands never enter the write grammar; even write-only flags
    // after them do not produce write-mode or confirmation errors.
    for read in [
        "bind",
        "view",
        "show",
        "unbind",
        "clear",
        "query",
        "positions",
    ] {
        let argv = vec![
            read.to_string(),
            "--json".to_string(),
            "--wallet".to_string(),
            WALLET.to_string(),
            "--yes".to_string(),
        ];
        let outcome = parse_owned(&argv, None);
        assert_eq!(outcome.exit_code(), 2);
        assert_eq!(syntax(outcome).message(), "unsupported command");
    }
}

#[test]
fn number_matrix_accepts_exact_decimal_domain_and_rejects_invalid_text_without_echo() {
    let accepted = [
        "1",
        "9007199254740992",
        "9007199254740993",
        "18446744073709551614",
    ];
    for text in accepted {
        let expected: u64 = text.parse().unwrap();
        let cases: [(&str, &str, PositionUnit); 4] = [
            (
                "deposit-collateral",
                "--liquidity-base-units",
                PositionUnit::LiquidityBaseUnits,
            ),
            (
                "withdraw-collateral",
                "--collateral-base-units",
                PositionUnit::CollateralBaseUnits,
            ),
            (
                "repay",
                "--liquidity-base-units",
                PositionUnit::LiquidityBaseUnits,
            ),
            (
                "borrow",
                "--liquidity-base-units",
                PositionUnit::LiquidityBaseUnits,
            ),
        ];
        for (command, amount_flag, unit) in cases {
            let argv = vec![
                command.to_string(),
                "--market".to_string(),
                MARKET.to_string(),
                "--reserve".to_string(),
                RESERVE.to_string(),
                amount_flag.to_string(),
                text.to_string(),
                "--json".to_string(),
            ];
            let command_parsed = parsed(parse_owned(&argv, None));
            let request = command_parsed.request();
            let amount = PositionAmount::from_action(request.action()).unwrap();
            assert_eq!(amount.unit(), unit);
            assert_eq!(amount.base_units(), Some(expected));
            let json = request_json(request);
            assert_eq!(
                json["action"]
                    .to_string()
                    .matches(&format!("\"{text}\""))
                    .count(),
                1
            );
            if command == "withdraw-collateral" {
                assert_eq!(json["action"]["withdraw"]["collateral"], text);
            }
        }
    }

    let rejected = [
        "0",
        "00",
        "01",
        "-1",
        "+1",
        "1.0",
        "1e3",
        "0x10",
        "",
        " 1",
        "1 ",
        "18446744073709551615",
        "18446744073709551616",
        "999999999999999999999999999",
        "١",
        "१२",
        "abc",
        "1_000",
    ];
    for text in rejected {
        for (command, amount_flag) in [
            ("deposit-collateral", "--liquidity-base-units"),
            ("withdraw-collateral", "--collateral-base-units"),
            ("repay", "--liquidity-base-units"),
            ("borrow", "--liquidity-base-units"),
        ] {
            let argv = vec![
                command.to_string(),
                "--market".to_string(),
                MARKET.to_string(),
                "--reserve".to_string(),
                RESERVE.to_string(),
                amount_flag.to_string(),
                text.to_string(),
            ];
            let outcome = parse_owned(&argv, None);
            assert_eq!(outcome.exit_code(), 2, "{command} {text:?}");
            let error = syntax(outcome);
            if !text.is_empty() && text.trim() == text {
                assert!(
                    !error.message().contains(text),
                    "error echoed rejected amount {text:?}"
                );
            }
        }
    }

    // Legal domain parsing is independent of funding: the upper bound parses
    // without any balance lookup, while one above it is rejected.
    let mut upper_argv = base_argv("borrow");
    let amount_index = upper_argv
        .iter()
        .position(|arg| arg == "--liquidity-base-units")
        .unwrap()
        + 1;
    upper_argv[amount_index] = "18446744073709551614".to_string();
    let upper = parsed(parse_owned(&upper_argv, None));
    assert_eq!(
        upper.request().action().liquidity_base_units(),
        Some(18_446_744_073_709_551_614)
    );
    let mut high_argv = upper_argv;
    high_argv[amount_index] = "18446744073709551615".to_string();
    let too_high = parse_owned(&high_argv, None);
    assert_eq!(syntax(too_high).message(), "invalid liquidity base units");
}

#[test]
fn address_matrix_requires_explicit_canonical_public_addresses_without_echo() {
    let explicit = parsed(parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--obligation",
            OBLIGATION,
            "--wallet",
            WALLET,
            "--liquidity-base-units",
            "40",
        ],
        None,
    ));
    assert_eq!(explicit.request().wallet().unwrap().as_str(), WALLET);
    assert_eq!(
        explicit.request().obligation().unwrap().as_str(),
        OBLIGATION
    );
    assert_eq!(explicit.request().market().as_str(), MARKET);
    assert_eq!(explicit.request().reserve().as_str(), RESERVE);

    let invalid_values = [
        "",
        "not-base58",
        "0OIl",
        "[7,7,7,7]",
        "SECRETKEYDONOTLEAK",
        "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9rx",
    ];
    for value in invalid_values {
        for (flag, slot) in [
            ("--wallet", "optional"),
            ("--market", "required"),
            ("--reserve", "required"),
            ("--obligation", "optional"),
        ] {
            let mut argv = base_argv("repay");
            if slot == "optional" {
                argv.push(flag.to_string());
                argv.push(value.to_string());
            } else {
                let position = argv.iter().position(|arg| arg == flag).expect("base flag");
                argv[position + 1] = value.to_string();
            }
            let outcome = parse_owned(&argv, None);
            assert_eq!(outcome.exit_code(), 2, "{flag} {value:?}");
            let error = syntax(outcome);
            assert!(!error.message().is_empty());
            if !value.is_empty() {
                assert!(
                    !error.message().contains(value),
                    "{flag} error echoed rejected input"
                );
            }
            if value == "SECRETKEYDONOTLEAK" {
                assert!(!error.message().contains("SECRET"));
            }
        }
    }
}

#[test]
fn endpoint_priority_trims_blanks_first_nonblank_invalid_never_falls_back() {
    let flag_wins = parsed(parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--rpc-url",
            "  https://flag.example/rpc  ",
        ],
        Some("https://env.example/rpc"),
    ));
    assert_eq!(flag_wins.rpc_url(), "https://flag.example/rpc");

    let blank_flag_uses_env = parsed(parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--rpc-url",
            " \t ",
        ],
        Some("  https://env.example/rpc  "),
    ));
    assert_eq!(blank_flag_uses_env.rpc_url(), "https://env.example/rpc");

    for env in [None, Some(""), Some("   \n\t")] {
        let default = parsed(parse_owned(&base_argv("repay"), env));
        assert_eq!(default.rpc_url(), DEFAULT_RPC);
    }

    let flag_blank_env_blank = parsed(parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--rpc-url",
            "   ",
        ],
        Some("   "),
    ));
    assert_eq!(flag_blank_env_blank.rpc_url(), DEFAULT_RPC);

    for valid in [
        "http://localhost:8899",
        "https://rpc.example.com/path?x=1",
        "https://[::1]:8899/rpc",
        "https://host",
        "https://host:65535",
        "HTTPS://Host.Example/rpc",
    ] {
        let command = parsed(parse(
            &[
                "repay",
                "--market",
                MARKET,
                "--reserve",
                RESERVE,
                "--liquidity-base-units",
                "40",
                "--rpc-url",
                valid,
            ],
            None,
        ));
        assert_eq!(command.rpc_url(), valid);
    }

    let invalid = [
        "ftp://example.com/rpc",
        "ws://example.com/rpc",
        "https://",
        "https:///path",
        "https://:443",
        "https://?query",
        "https://user:pass@example.com/rpc",
        "https://user@example.com/rpc",
        "https://example.com/rpc#fragment",
        "not-a-url",
        "https://example.com:0",
        "https://example.com:99999",
        "https://example.com:abc",
        "https://example.com:",
        "https://ho st/rpc",
        "https://example.com\\path",
        "https://.",
        "https://[::1",
        "https://[]:8899",
    ];
    for url in invalid {
        // Invalid non-blank flag never falls back to a valid env.
        let flag_invalid = parse(
            &[
                "repay",
                "--market",
                MARKET,
                "--reserve",
                RESERVE,
                "--liquidity-base-units",
                "40",
                "--rpc-url",
                url,
            ],
            Some("https://env.example/rpc"),
        );
        let error = syntax(flag_invalid);
        assert_eq!(error.message(), "invalid mainnet RPC URL");
        assert!(!error.message().contains(url));
        assert!(!error.message().contains("env.example"));

        // Invalid non-blank env never falls back to the default.
        let env_invalid = parse_owned(&base_argv("repay"), Some(url));
        let error = syntax(env_invalid);
        assert_eq!(error.message(), "invalid mainnet RPC URL");
        assert!(!error.message().contains(url));
    }

    // Credentials in a valid URL's query are kept for transport but never
    // printed by debug or errors; an invalid credential URL is also safe.
    let credential_url = "https://rpc.example/path?api-key=topsecret";
    let with_secret = parsed(parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--rpc-url",
            credential_url,
        ],
        None,
    ));
    assert_eq!(with_secret.rpc_url(), credential_url);
    let debug = format!("{with_secret:?}");
    assert!(!debug.contains("topsecret"));
    assert!(!debug.contains("rpc.example"));
    assert!(debug.contains("<redacted>"));

    let invalid_credential = parse(
        &[
            "repay",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "40",
            "--rpc-url",
            "https://user:topsecret@rpc.example/path",
        ],
        Some("https://env.example/rpc"),
    );
    let error = syntax(invalid_credential);
    assert!(!error.message().contains("topsecret"));
    assert!(!error.message().contains("rpc.example"));
    let error_debug = format!("{error:?}");
    assert!(!error_debug.contains("topsecret"));
    assert!(!error_debug.contains("rpc.example"));
}

#[test]
fn network_and_config_matrix_only_mainnet_beta_and_nonempty_config() {
    let default = parsed(parse_owned(&base_argv("repay"), None));
    assert_eq!(default.request().scope().network, Network::MainnetBeta);
    assert_eq!(default.request().scope().config_id.0, "default");

    let mainnet = parsed(parse_owned(
        &with_extra(
            "repay",
            &["--network", "mainnet-beta", "--config", "config-custom"],
        ),
        None,
    ));
    assert_eq!(mainnet.request().scope().network, Network::MainnetBeta);
    assert_eq!(mainnet.request().scope().config_id.0, "config-custom");

    for network in ["devnet", "testnet", "mainnet", "unknown"] {
        let outcome = parse_owned(&with_extra("repay", &["--network", network]), None);
        assert_eq!(outcome.exit_code(), 2);
        let error = syntax(outcome);
        assert!(
            error.message() == "only mainnet-beta is supported"
                || error.message() == "unsupported network name"
        );
        assert!(!error.message().contains(network));
    }

    let empty_config = parse_owned(&with_extra("repay", &["--config", ""]), None);
    assert_eq!(
        syntax(empty_config).message(),
        "configuration id must not be empty"
    );
}

#[test]
fn exit_code_routing_helpers_are_checkable_for_parse_and_report_boundary() {
    let help = parse(&["help"], None);
    assert_eq!(help.exit_code(), 0);
    let parsed = parse_owned(&base_argv("repay"), None);
    assert_eq!(parsed.exit_code(), 0);
    let syntax_error = parse(&["repay"], None);
    assert_eq!(syntax_error.exit_code(), 2);
    assert_eq!(syntax(syntax_error).exit_code(), 2);
    assert_eq!(syntax(parse(&[], None)).exit_code(), 2);

    // Keep the report exit mapping entry point referenced here so the input
    // and projection exit codes stay discoverable in one CLI test target.
    let _ = position_report_exit_code;
    let _ = PositionParseOutcome::exit_code;
    let _ = ParsedPositionCommand::request;
    let _ = PositionAction::withdraw_collateral(1).unwrap();
    let _ = WithdrawAmount::All;
}

#[test]
fn parsed_request_projects_early_refusal_without_wallet_or_mint_and_exit_one() {
    // Counterexample first: an execute request without the confirmed digest
    // pair is a stderr-only syntax error (exit 2) and produces no report.
    let syntax_outcome = parse_owned(&with_extra("borrow", &["--execute"]), None);
    assert_eq!(syntax_outcome.exit_code(), 2);
    assert_eq!(syntax(syntax_outcome).exit_code(), 2);

    let command = parsed(parse_owned(&base_argv("borrow"), None));
    let request = command.request();
    assert!(request.wallet().is_none());
    assert_eq!(command.output_mode(), OutputMode::Text);

    let failure = PositionTaskResult::<uniclaviger_data::position::PositionPlan>::Failed(
        uniclaviger_data::position::PositionFailure::new(PositionError::SnapshotIncomplete),
    );
    let failure = failure.failure().expect("typed failure");
    let report = PositionReport::early_refusal(
        PolicyVersion(POSITION_POLICY_VERSION),
        request.action().command(),
        request.mode(),
        request.wallet().cloned(),
        request.wallet().cloned(),
        Some(request.market().clone()),
        request.obligation().cloned(),
        Some(request.action()),
        Some(request.reserve().clone()),
        None,
        Vec::new(),
        failure.error(),
        Some(failure.next_action().to_string()),
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
    assert_eq!(report.command(), request.action().command());
    assert_eq!(report.mode(), request.mode());
    assert_eq!(
        report.status(),
        uniclaviger_data::position::PositionStatus::Refused
    );
    assert_eq!(position_report_exit_code(&report), 1);

    let json = match PositionReportProjectionTask::run(&report, OutputMode::Json) {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected JSON projection, got {other:?}"),
    };
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "tx-output/v2");
    assert_eq!(value["command"], "borrow");
    assert_eq!(value["mode"], "simulate");
    assert_eq!(value["status"], "refused");
    assert_eq!(value["submitted"], false);
    assert_eq!(value["error"], "SnapshotIncomplete");
    assert!(value["wallet"].is_null());
    assert!(value["expectedSigner"].is_null());
    assert!(value["mint"].is_null());
    assert!(value["obligation"].is_null());
    assert_eq!(value["market"], MARKET);
    assert_eq!(value["reserve"], RESERVE);
    assert_eq!(value["action"], serde_json::json!({"borrow":"40"}));
    assert_eq!(value["amount"]["unit"], "liquidity-base-units");
    assert_eq!(value["amount"]["value"], "40");
    let reason_fields: std::collections::BTreeSet<String> = value["missingReasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["field"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        reason_fields.len(),
        value["missingReasons"].as_array().unwrap().len()
    );
    for field in [
        "wallet",
        "expectedSigner",
        "obligation",
        "mint",
        "accounts",
        "quote",
        "fees",
        "rent",
        "risk",
        "simulation",
        "signature",
        "confirmationDigest",
        "expiresAt",
    ] {
        assert!(reason_fields.contains(field), "missing reason {field}");
    }

    let text = match PositionReportProjectionTask::run(&report, OutputMode::Text) {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected text projection, got {other:?}"),
    };
    assert!(text.contains("Schema version: tx-output/v2"));
    assert!(text.contains("Command: borrow"));
    assert!(text.contains("Wallet: null (wallet was not resolved)"));
    assert!(text.contains("Mint: null (mint was not read)"));
    assert!(text.contains("Next action: "));
    assert!(!text.contains("PRIVATE KEY"));
    assert!(!text.to_ascii_lowercase().contains("passphrase"));
}

// ---------------------------------------------------------------------------
// I02a: root command recognition, help/version branches and error ordering.
// ---------------------------------------------------------------------------

fn root(argv: &[&str]) -> RootParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    parse_root_argv(&owned)
}

fn root_syntax(outcome: RootParseOutcome) -> &'static str {
    match outcome {
        RootParseOutcome::Syntax(error) | RootParseOutcome::LateSyntax(error) => {
            assert_eq!(error.exit_code(), 2);
            assert_eq!(error.message(), error.to_string());
            error.message()
        }
        other => panic!("expected root syntax error, got {other:?}"),
    }
}

fn root_command(outcome: RootParseOutcome) -> uniclaviger_terminal::ParsedRootCommand {
    match outcome {
        RootParseOutcome::Command(parsed) => parsed,
        other => panic!("expected parsed root command, got {other:?}"),
    }
}

#[test]
fn root_aliases_help_version_and_error_ordering_follow_terminal_parse_root() {
    // All documented root commands and aliases are recognized exactly once.
    for (argv, expected) in [
        (&["bind"][..], RootCommand::Bind),
        (&["view"][..], RootCommand::View),
        (&["show"][..], RootCommand::View),
        (&["unbind"][..], RootCommand::Unbind),
        (&["clear"][..], RootCommand::Unbind),
        (&["query"][..], RootCommand::Query),
        (&["positions"][..], RootCommand::Query),
    ] {
        assert_eq!(root_command(root(argv)).command(), expected, "{argv:?}");
    }

    let parsed = root_command(root(&[
        "positions",
        "--json",
        "--network",
        "devnet",
        "--config",
        "cfg",
        "--rpc-url",
        " http://rpc.example ",
        "--portfolio-url",
        "http://portfolio.example",
        "--metrics-url",
        "http://metrics.example",
    ]));
    assert_eq!(parsed.command(), RootCommand::Query);
    assert!(parsed.json());
    assert_eq!(parsed.network(), Network::Devnet);
    assert_eq!(parsed.config_id(), "cfg");
    assert_eq!(parsed.rpc_url(), Some(" http://rpc.example "));
    assert_eq!(parsed.portfolio_url(), Some("http://portfolio.example"));
    assert_eq!(parsed.metrics_url(), Some("http://metrics.example"));

    // Help is immediate during the root scan, at the documented trigger point.
    for argv in [
        &["--help"][..],
        &["-h"][..],
        &["help"][..],
        &["bind", "--help"][..],
        &["view", "-h"][..],
        &["positions", "--help"][..],
        &["--help", "--bad"][..],
        &["bind", "help"][..],
    ] {
        assert_eq!(
            root(argv),
            RootParseOutcome::Help(RootHelpTopic::Root),
            "{argv:?}"
        );
    }
    assert_eq!(
        root_syntax(root(&["--bad", "--help"])),
        "unsupported option"
    );
    assert_eq!(
        root_syntax(root(&["--network", "bad", "--help"])),
        "unsupported network name"
    );

    // Version is checked after the scan and after root help but before the
    // missing-command, write-flag and unknown-command checks.
    for argv in [
        &["--version"][..],
        &["-V"][..],
        &["version"][..],
        &["version", "bind"][..],
        &["--version", "--market", "ignored"][..],
    ] {
        assert_eq!(root(argv), RootParseOutcome::Version, "{argv:?}");
    }
    assert_eq!(
        root_syntax(root(&["--version", "--bad"])),
        "unsupported option"
    );
    assert_eq!(
        root(&["version", "--help"]),
        RootParseOutcome::Help(RootHelpTopic::Root)
    );

    // Position command tokens route to the position entry before root parsing;
    // the specialized help predicates stay exact.
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert_eq!(root(&[command]), RootParseOutcome::Position);
        assert_eq!(
            root(&[command, "--help"]),
            RootParseOutcome::Help(RootHelpTopic::Position)
        );
        assert_eq!(
            root(&[command, "-h"]),
            RootParseOutcome::Help(RootHelpTopic::Position)
        );
    }
    assert_eq!(
        root(&["help", "repay"]),
        RootParseOutcome::Help(RootHelpTopic::Position)
    );
    assert_eq!(root(&["repay", "help"]), RootParseOutcome::Position);

    // Syntax errors keep their fixed messages and original precedence.
    for (argv, message) in [
        (&[][..], ""),
        (&["--network"][..], "missing network name"),
        (&["--network", "bad"][..], "unsupported network name"),
        (&["--config"][..], "missing configuration id"),
        (&["--config", ""][..], "configuration id must not be empty"),
        (&["--rpc-url"][..], "missing mainnet RPC endpoint"),
        (
            &["--portfolio-url"][..],
            "missing mainnet portfolio API endpoint",
        ),
        (
            &["--metrics-url"][..],
            "missing mainnet metrics API endpoint",
        ),
        (&["--signer-socket"][..], "missing signer socket path"),
        (&["--market"][..], "missing market account"),
        (&["--obligation"][..], "missing obligation account"),
        (&["--reserve"][..], "missing reserve account"),
        (
            &["--liquidity-base-units"][..],
            "missing liquidity base units",
        ),
        (
            &["--collateral-base-units"][..],
            "missing collateral base units",
        ),
        (&["--wallet"][..], "missing wallet address"),
        (&["--confirm-digest"][..], "missing confirmation digest"),
        (&["--bogus"][..], "unsupported option"),
        (&["bind", "extra"][..], "unexpected extra argument"),
    ] {
        if argv.is_empty() {
            assert_eq!(root(argv), RootParseOutcome::MissingCommand);
        } else {
            assert_eq!(root_syntax(root(argv)), message, "{argv:?}");
            assert!(matches!(root(argv), RootParseOutcome::Syntax(_)));
        }
    }
    // Missing command wins over late write-only options; with a command the
    // write-only check wins over alias/unknown-command resolution.
    assert_eq!(root(&["--all"]), RootParseOutcome::MissingCommand);
    assert_eq!(root_syntax(root(&["--all", "bind"])), "unsupported option");
    assert_eq!(
        root_syntax(root(&["bind", "--market", "x"])),
        "unsupported option"
    );
    assert_eq!(root_syntax(root(&["nosuch"])), "unsupported command");
    assert!(matches!(
        root(&["bind", "--market", "x"]),
        RootParseOutcome::LateSyntax(_)
    ));

    // ShowHelp and ShowVersion are the single text sources.
    let root_help = show_help(RootHelpTopic::Root);
    assert!(root_help.starts_with("usage: uniclaviger <bind|view|show|unbind|clear|query>"));
    for required in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
        "--signer-socket <path>",
        "uniclaviger --version",
    ] {
        assert!(root_help.contains(required), "root help missing {required}");
    }
    assert!(root_help.ends_with('\n'));
    let position_help = show_help(RootHelpTopic::Position);
    assert!(
        position_help.starts_with(
            "usage: uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow>"
        )
    );
    assert!(position_help.contains("--signer-socket <path>"));
    assert!(position_help.ends_with('\n'));
    let bridge_help = show_help(RootHelpTopic::Bridge);
    assert!(bridge_help.starts_with(
        "usage: uniclaviger <routes|quote|prepare|approve|burn|status|resume|reattest|receive>"
    ));
    assert!(bridge_help.contains("--signer-socket <path>"));
    assert!(bridge_help.ends_with('\n'));
    assert_eq!(
        show_version(),
        format!("uniclaviger {}\n", env!("CARGO_PKG_VERSION"))
    );
}
