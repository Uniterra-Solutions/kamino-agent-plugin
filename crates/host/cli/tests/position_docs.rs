//! T19 documentation, CLI and smoke-test consistency checks.
//!
//! Counterexamples come first: stale P0/no-write statements and removed
//! TTY/single-digest authorization must be absent from docs and rejected by the
//! real position-management argv parser. Positive checks then compare the
//! documented commands, flags, approval posture (D1 B/D2 A/D3 A/D4 A), public
//! RPC privacy, socket selection, confirmation digest and 300000 ms TTL,
//! signature lookup, v1 migration and exit codes against the actual CLI
//! grammar, schema, fixture, constants and projection helpers. The manual
//! mainnet smoke source is also checked to stay ignored/opt-in and
//! simulation-only without running any ignored network test.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uniclaviger_data::position::{
    MAX_NETWORK_FEE_LAMPORTS, MAX_RENT_LAMPORTS, POSITION_OUTPUT_SCHEMA_VERSION,
    POSITION_POLICY_VERSION, PREVIEW_TTL_MILLIS, PositionAction, PositionError, PositionMode,
    PositionReport, PositionStatus, SimulationReceipt,
};
use uniclaviger_data::shapes::{AccountId, MintId, Slot, Timestamp, WalletAddress};
use uniclaviger_data::write::{
    AccountMetaPlan, ConfirmationDigest, MessageDigest, PolicyVersion, SignatureBytes,
    SimulationOutcome, UnsignedMessage, WriteErrorCode,
};
use uniclaviger_terminal::{
    PositionParseOutcome, parse_position_argv, position_help_text, position_report_exit_code,
};

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const DEFAULT_RPC: &str = "https://api.mainnet-beta.solana.com";
const DIGEST_LOWER: &str = "abababababababababababababababababababababababababababababababab";
const DIGEST_UPPER: &str = "ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn read_repo(relative: &str) -> String {
    let path = workspace_root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn read_json(relative: &str) -> Value {
    serde_json::from_str(&read_repo(relative)).expect("repo JSON")
}

fn docs_bundle() -> String {
    [
        read_repo("README.md"),
        read_repo("docs/cli.md"),
        read_repo("docs/security.md"),
        read_repo("docs/signing/README.md"),
        read_repo("docs/signing/limits.md"),
        read_repo("docs/signing/signer-host.md"),
    ]
    .join("\n")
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
            "withdraw-collateral".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            RESERVE.to_string(),
            "--collateral-base-units".to_string(),
            "50".to_string(),
        ],
        other => panic!("unknown command {other}"),
    }
}

fn with_extra(command: &str, extra: &[&str]) -> Vec<String> {
    let mut argv = base_argv(command);
    argv.extend(extra.iter().map(|value| (*value).to_string()));
    argv
}

fn parse(argv: &[String], env_rpc_url: Option<&str>) -> PositionParseOutcome {
    parse_position_argv(argv, env_rpc_url, None)
}

fn parsed(
    argv: &[String],
    env_rpc_url: Option<&str>,
) -> uniclaviger_terminal::ParsedPositionCommand {
    match parse(argv, env_rpc_url) {
        PositionParseOutcome::Parsed(parsed) => parsed,
        other => panic!("expected parsed command for {argv:?}, got {other:?}"),
    }
}

fn assert_syntax(argv: &[String], env_rpc_url: Option<&str>) {
    match parse(argv, env_rpc_url) {
        PositionParseOutcome::Syntax(error) => {
            assert_eq!(error.exit_code(), 2, "syntax error must exit 2");
            assert_eq!(error.exit_code(), 2);
            assert_eq!(parse(argv, env_rpc_url).exit_code(), 2);
        }
        other => panic!("expected syntax rejection for {argv:?}, got {other:?}"),
    }
}

#[test]
fn stale_p0_statements_and_legacy_authorization_are_absent_or_rejected() {
    let readme = read_repo("README.md");
    let signing_readme = read_repo("docs/signing/README.md");
    let limits = read_repo("docs/signing/limits.md");
    let signer_host = read_repo("docs/signing/signer-host.md");
    let all_docs = docs_bundle();

    // Counterexamples first: removed P0/TTY/single-digest statements must not
    // survive anywhere in the currently maintained CLI/signing docs.
    for stale in [
        "P0 does not provide a real mainnet send flow",
        "P0 **does not provide a real mainnet write flow or tests**",
        "P0 has no real mainnet writes",
        "P0 does not provide a real mainnet send flow or tests",
        "TTY text mode requires entering the full digest to continue",
        "Stage 1 (or TTY text mode) reads the public signer identity",
        "the report is `tx-output/v1`",
        "legacy `--confirm-digest <hex>` reconstructs the same intent",
    ] {
        assert!(
            !all_docs.contains(stale),
            "stale or contradictory documentation survived: {stale:?}"
        );
    }
    // No sensitive material or real key shapes in any maintained doc.
    for forbidden in [
        "BEGIN PRIVATE KEY",
        "BEGIN OPENSSH PRIVATE KEY",
        "BEGIN ENCRYPTED PRIVATE KEY",
        "seed phrase:",
        "api-key=topsecret",
    ] {
        assert!(
            !all_docs.contains(forbidden),
            "documentation contains sensitive material marker {forbidden:?}"
        );
    }
    for doc in [&readme, &signing_readme, &limits, &signer_host] {
        assert!(
            !doc.to_ascii_lowercase().contains("private key"),
            "docs must not contain private-key material examples"
        );
    }

    // Removed authorization flows are rejected by the real parser at exit 2.
    for argv in [
        // Old single-digest flow (without the mandatory --execute pair).
        with_extra("repay", &["--confirm-digest", DIGEST_LOWER]),
        // --execute alone, or confirmed digest without execute.
        with_extra("repay", &["--execute"]),
        // Mixed simulate-only and execute/confirm-digest.
        with_extra(
            "repay",
            &[
                "--simulate-only",
                "--execute",
                "--confirm-digest",
                DIGEST_LOWER,
            ],
        ),
        with_extra(
            "repay",
            &["--simulate-only", "--confirm-digest", DIGEST_LOWER],
        ),
        // Old TTY/yes confirmation flag.
        with_extra("repay", &["--yes"]),
        with_extra("repay", &["-y"]),
        // D4 A: repay --all is not supported; D3 A still forbids borrow --all.
        with_extra("repay", &["--all"]),
        with_extra("borrow", &["--all"]),
        // Old v1 write-only flags are gone.
        with_extra("repay", &["--obligation-id", "1"]),
        with_extra("repay", &["--obligation-tag", "0"]),
        // Only mainnet-beta is accepted.
        with_extra("repay", &["--network", "devnet"]),
        with_extra("repay", &["--network", "testnet"]),
    ] {
        assert_syntax(&argv, None);
    }

    // First non-blank invalid RPC candidate fails and never falls back to env
    // or the default endpoint.
    assert_syntax(
        &with_extra("repay", &["--rpc-url", "not-a-url"]),
        Some("https://env.example/rpc"),
    );
    assert_syntax(
        &base_argv("repay"),
        Some("https://env.example/rpc#fragment"),
    );
    assert_syntax(
        &with_extra("repay", &["--rpc-url", "https://user:pass@rpc.example/rpc"]),
        Some("https://env.example/rpc"),
    );

    // Positive controls: blank candidates are skipped and old v1 digest text
    // does not parse as a v1 preview document; v2 docs state the migration.
    let from_env = parsed(
        &with_extra("repay", &["--rpc-url", " \t "]),
        Some("  https://env.example/rpc  "),
    );
    assert_eq!(from_env.rpc_url(), "https://env.example/rpc");
    let defaulted = parsed(&base_argv("repay"), Some("   "));
    assert_eq!(defaulted.rpc_url(), DEFAULT_RPC);
    assert!(all_docs.contains("tx-preview/v1"));
    assert!(all_docs.contains("tx-output/v2"));
    assert!(all_docs.contains("old digest"));
}

#[test]
fn documented_approval_privacy_socket_ttl_and_signature_lookup_match_actual_contracts() {
    let cli = read_repo("docs/cli.md");
    let security = read_repo("docs/security.md");
    let signing_readme = read_repo("docs/signing/README.md");
    let limits = read_repo("docs/signing/limits.md");
    let signer_host = read_repo("docs/signing/signer-host.md");
    let all_docs = docs_bundle();

    // Actual constants and docs must agree. The v2 confirmation domain and
    // canonical encoding are owned only by write-transaction position_digest.
    assert_eq!(PREVIEW_TTL_MILLIS, 300_000);
    let digest_encoder = read_repo("crates/components/write-transaction/src/position_digest.rs");
    assert!(digest_encoder.contains("kamino-write-confirmation/v2"));
    assert!(
        !read_repo("crates/data/shared/src/position.rs").contains("kamino-write-confirmation/v2")
    );
    assert_eq!(POSITION_POLICY_VERSION, 2);
    assert_eq!(POSITION_OUTPUT_SCHEMA_VERSION, "tx-output/v2");
    assert_eq!(MAX_NETWORK_FEE_LAMPORTS, 5_000);
    assert_eq!(MAX_RENT_LAMPORTS, 10_000_000);

    for (label, text) in [
        ("docs/cli", &cli),
        ("docs/security", &security),
        ("docs/signing/README", &signing_readme),
        ("docs/signing/limits", &limits),
        ("docs/signing/signer-host", &signer_host),
    ] {
        // Every maintained doc states the public execution, TTL, and truth
        // rules without internal governance jargon.
        assert!(
            text.contains("--execute --confirm-digest <64 hex>"),
            "{label} missing explicit execute syntax"
        );
        assert!(
            text.contains("--simulate-only"),
            "{label} missing simulate-only mode"
        );
        assert!(
            text.contains("do not sign") && text.contains("do not send"),
            "{label} missing default simulate no-sign/no-send statement"
        );
        assert!(
            text.contains("300000 ms")
                && text.contains("300 seconds")
                && text.contains("expiresAt"),
            "{label} missing 300000 ms TTL/expiry"
        );
        assert!(
            text.contains("clock regression") || text.contains("backward time"),
            "{label} missing clock regression rejection"
        );
        assert!(
            text.contains("getSignatureStatuses"),
            "{label} missing signature status lookup"
        );
        assert!(
            text.contains("confirmed") && text.contains("finalized") && text.contains("err=null"),
            "{label} missing confirmed/finalized err=null truth rule"
        );
        assert!(
            text.contains("unknown") && text.contains("submitted=null"),
            "{label} missing unknown signature retention semantics"
        );
    }

    // Public behavior rules are explicit in the docs (no internal decision
    // identifiers or approval-meeting wording).
    for required in [
        "first borrow of a new reserve",
        "first borrow",
        "fixed-amount",
        "`repay --all` is unsupported",
        "legacy TTY confirmation and single `--confirm-digest`",
        "old v1 digest",
        "public wallet address",
        "transaction intent",
        "do not open the signer socket",
        "--simulate-only",
        "clock regression",
        "backward time",
        "300000 ms",
        "300 seconds",
        "expiresAt",
        "kamino-write-confirmation/v2",
        "SHA-256",
        "policy version `2`",
        "issuedAt + 300000 ms",
        "no TTL reset",
        "PreviewExpiresIn300Seconds",
        "getSignatureStatuses",
        "searchTransactionHistory",
        "submitted=null",
        "local signature retained",
        "never automatically re-sign",
    ] {
        assert!(all_docs.contains(required), "docs missing {required:?}");
    }
    for forbidden in ["D1 B", "D2 A", "D3 A", "D4 A", "chairman"] {
        assert!(
            !all_docs.contains(forbidden),
            "public docs contain internal governance jargon {forbidden:?}"
        );
    }

    // Public RPC privacy and precedence.
    for required in [
        "https://api.mainnet-beta.solana.com",
        "--rpc-url",
        "UNICLAVIGER_RPC_URL",
        "trim",
        "blank candidates are skipped",
        "the first non-empty candidate, if invalid",
        "without falling back",
        "are only for read-only",
        "UNICLAVIGER_PORTFOLIO_URL",
        "UNICLAVIGER_METRICS_URL",
        "--portfolio-url",
        "--metrics-url",
        "same immutable endpoint",
    ] {
        assert!(
            all_docs.contains(required),
            "docs missing RPC rule {required:?}"
        );
    }

    // Socket precedence, execute-only behavior and control socket separation.
    for required in [
        "--signer-socket",
        "UNICLAVIGER_SIGNER_SOCKET",
        "takes precedence over",
        "execute-only",
        "control socket",
        "sign socket",
        "never the control socket",
        "receives no key paths",
        "GetIdentity",
        "SignMessage",
    ] {
        assert!(
            all_docs.contains(required),
            "docs missing signer socket rule {required:?}"
        );
    }

    // Four commands, syntax, help and amount/unit boundaries.
    for required in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
        "--market",
        "--reserve",
        "--liquidity-base-units",
        "--collateral-base-units",
        "--obligation",
        "--wallet",
        "--json",
        "--network",
        "--config",
        "--help",
        "-h",
        "18446744073709551614",
        "only `mainnet-beta` is supported",
    ] {
        assert!(
            all_docs.contains(required),
            "docs missing command/syntax rule {required:?}"
        );
    }

    // Digest binding, TTL, expiry and countdown warnings.
    for required in [
        "kamino-write-confirmation/v2",
        "SHA-256",
        "policy version `2`",
        "300000 ms",
        "300 seconds",
        "issuedAt + 300000 ms",
        "expiresAt",
        "clock regression",
        "backward time",
        "PreviewExpiresIn300Seconds",
        "no TTL reset",
    ] {
        assert!(
            all_docs.contains(required),
            "docs missing digest/TTL rule {required:?}"
        );
    }

    // Signature lookup, non-claiming rules and migration.
    for required in [
        "getSignatureStatuses",
        "searchTransactionHistory",
        "confirmed",
        "finalized",
        "err=null",
        "processed",
        "submitted=null",
        "local signature retained",
        "never automatically re-sign",
        "tx-preview/v1",
        "tx-output/v2",
        "Only `status=confirmed` may be booked",
        "for `unknown`, first query `getSignatureStatuses` with the report `signature`",
    ] {
        assert!(
            all_docs.contains(required),
            "docs missing status/migration rule {required:?}"
        );
    }

    // Actual help text matches documented commands, modes and privacy notes.
    let help = position_help_text();
    for required in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
        "--market",
        "--reserve",
        "--obligation",
        "--wallet",
        "--json",
        "--network <mainnet-beta>",
        "--config",
        "--rpc-url",
        "--simulate-only",
        "--execute --confirm-digest <64 hex>",
        "--help, -h",
        "never signs or sends",
        "RPC endpoint sees your",
        "public wallet address and transaction intent",
        "https://api.mainnet-beta.solana.com",
        "UNICLAVIGER_RPC_URL",
        "only mainnet-beta is supported",
        "--yes",
    ] {
        assert!(help.contains(required), "help missing {required:?}");
    }
    let cli_source = read_repo("crates/host/cli/src/position_cli.rs");
    let terminal_lib = read_repo("crates/plugins/terminal/src/lib.rs");
    let terminal_position = read_repo("crates/plugins/terminal/src/position_input.rs");
    assert!(!cli_source.contains("extract_signer_socket"));
    assert!(!cli_source.contains("option_takes_value"));
    assert!(!cli_source.contains("resolve_signer_socket"));
    assert!(cli_source.contains("parse_position_argv("));
    assert!(terminal_lib.contains("fn extract_signer_socket"));
    assert!(terminal_lib.contains("fn resolve_signer_socket"));
    assert!(terminal_position.contains("--signer-socket"));
    assert!(terminal_position.contains("env_signer_socket"));
    // I31a: terminal owns the single tx-output/v2 projection; Host has no
    // duplicate exit-code mapping and data carries no report judgement/mapping.
    let position_data = read_repo("crates/data/shared/src/position.rs");
    let position_output = read_repo("crates/plugins/terminal/src/position_output.rs");
    assert!(!cli_source.contains("hosted_exit_code"));
    assert!(cli_source.contains("position_report_exit_code"));
    assert!(cli_source.contains(".map(position_report_exit_code)"));
    assert!(!position_data.contains("PositionReportVariant"));
    assert!(!position_data.contains("pub fn variant("));
    assert!(!position_data.contains("pub fn has_plan("));
    assert!(!position_data.contains("planned position report carries"));
    assert!(!position_data.contains("pub fn as_str("));
    assert!(!position_data.contains("fn render_position_"));
    assert!(position_output.contains("fn render_position_json("));
    assert!(position_output.contains("fn render_position_text("));
    assert!(position_output.contains("pub fn position_report_exit_code("));
    assert!(position_output.contains("fn status_label("));
    assert!(position_output.contains("fn command_label("));
    assert!(position_output.contains("fn mode_label("));
    assert!(
        !std::path::Path::new(&format!(
            "{}/crates/host/cli/src/signer_socket.rs",
            workspace_root().display()
        ))
        .exists()
    );

    // Real parser accepts all four documented commands and both documented
    // simulate forms; explicit execute requires the exact pair with 64 hex.
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        let default = parsed(&base_argv(command), None);
        let simulate = parsed(&with_extra(command, &["--simulate-only"]), None);
        assert_eq!(default, simulate);
        assert_eq!(default.request().mode(), PositionMode::Simulate);
        assert_eq!(default.rpc_url(), DEFAULT_RPC);
        assert_eq!(default.request().scope().network.as_str(), "mainnet-beta");
    }
    let withdraw_all = parsed(
        &[
            "withdraw-collateral".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            RESERVE.to_string(),
            "--all".to_string(),
        ],
        None,
    );
    assert!(withdraw_all.request().action().is_withdraw_all());

    let execute = parsed(
        &with_extra(
            "repay",
            &[
                "--wallet",
                WALLET,
                "--obligation",
                OBLIGATION,
                "--execute",
                "--confirm-digest",
                DIGEST_UPPER,
                "--json",
            ],
        ),
        None,
    );
    assert_eq!(
        execute.request().mode(),
        PositionMode::Execute(ConfirmationDigest::parse_hex(DIGEST_UPPER).unwrap())
    );
    assert_eq!(
        execute.output_mode(),
        uniclaviger_data::contracts::OutputMode::Json
    );
    assert_eq!(execute.request().wallet().unwrap().as_str(), WALLET);
    assert_eq!(execute.request().obligation().unwrap().as_str(), OBLIGATION);

    let upper_argv = vec![
        "borrow".to_string(),
        "--market".to_string(),
        MARKET.to_string(),
        "--reserve".to_string(),
        RESERVE.to_string(),
        "--liquidity-base-units".to_string(),
        "18446744073709551614".to_string(),
    ];
    let upper = parsed(&upper_argv, None);
    assert_eq!(
        upper.request().action().liquidity_base_units(),
        Some(18_446_744_073_709_551_614)
    );
    let mut too_high = upper_argv.clone();
    let amount_index = too_high
        .iter()
        .position(|arg| arg == "--liquidity-base-units")
        .unwrap()
        + 1;
    too_high[amount_index] = "18446744073709551615".to_string();
    assert_syntax(&too_high, None);
    let mut zero = upper_argv;
    zero[amount_index] = "0".to_string();
    assert_syntax(&zero, None);
    let mut leading_zero = too_high;
    leading_zero[amount_index] = "01".to_string();
    assert_syntax(&leading_zero, None);

    // Endpoint precedence matches docs: flag > env > default; trim; blank
    // skipped; first non-empty invalid fails without fallback.
    let flag = parsed(
        &with_extra("repay", &["--rpc-url", "  https://flag.example/rpc  "]),
        Some("https://env.example/rpc"),
    );
    assert_eq!(flag.rpc_url(), "https://flag.example/rpc");
    let env = parsed(
        &with_extra("repay", &["--rpc-url", "   "]),
        Some("  https://env.example/rpc  "),
    );
    assert_eq!(env.rpc_url(), "https://env.example/rpc");
    let default = parsed(&base_argv("repay"), None);
    assert_eq!(default.rpc_url(), DEFAULT_RPC);
}

#[test]
fn schema_fixture_migration_and_exit_codes_match_documented_truth_table() {
    let cli_doc = read_repo("docs/cli.md");
    let schema = read_json("contracts/position/tx-output-v2.schema.json");
    let fixture = read_json("fixtures/transactions/position-output.json");
    let digest_fixture = read_json("fixtures/transactions/position-digest.json");

    assert_eq!(
        schema["properties"]["schemaVersion"]["const"],
        "tx-output/v2"
    );
    assert_eq!(
        schema["properties"]["status"]["enum"],
        serde_json::json!([
            "simulated",
            "confirmed",
            "refused",
            "simulation_failed",
            "needs_preview",
            "failed",
            "rejected",
            "unknown"
        ])
    );
    assert_eq!(
        schema["properties"]["command"]["enum"],
        serde_json::json!([
            "deposit-collateral",
            "withdraw-collateral",
            "repay",
            "borrow"
        ])
    );
    assert_eq!(
        schema["properties"]["mode"]["enum"],
        serde_json::json!(["simulate", "execute"])
    );

    // Every required v2 field documented in the README exists in the schema
    // and is listed in the report fixture.
    let required = schema["required"].as_array().expect("required fields");
    for field in required {
        let field = field.as_str().expect("required field string");
        assert!(
            cli_doc.contains(field),
            "docs/cli.md must document tx-output/v2 field {field:?}"
        );
        assert!(
            fixture.get(field).is_some(),
            "fixture missing required field {field:?}"
        );
    }
    for field in [
        "schemaVersion",
        "policyVersion",
        "command",
        "mode",
        "status",
        "submitted",
        "signature",
        "network",
        "wallet",
        "expectedSigner",
        "market",
        "obligation",
        "action",
        "reserve",
        "mint",
        "amount",
        "accounts",
        "quote",
        "fees",
        "rent",
        "totalRentLamports",
        "risk",
        "simulation",
        "warnings",
        "confirmationDigest",
        "expiresAt",
        "error",
        "nextAction",
        "missingReasons",
    ] {
        assert!(
            required.iter().any(|entry| entry == field),
            "schema missing {field}"
        );
    }

    // Migration fixture is the v2 simulated document; docs contain the old
    // tx-preview/v1 marker and new tx-output/v2 semantics.
    assert_eq!(fixture["schemaVersion"], "tx-output/v2");
    assert_eq!(fixture["mode"], "simulate");
    assert_eq!(fixture["status"], "simulated");
    assert_eq!(fixture["submitted"], false);
    assert_eq!(fixture["signature"], Value::Null);
    assert_eq!(fixture["command"], "repay");
    assert_eq!(fixture["amount"]["unit"], "liquidity-base-units");
    assert_eq!(fixture["amount"]["value"], "40");
    assert_eq!(fixture["quote"]["kind"], "repay");
    assert_eq!(fixture["quote"]["settledDebt"], "40");
    assert_eq!(fixture["quote"]["actualDebit"], "40");
    assert!(fixture["confirmationDigest"].is_string());
    assert!(fixture["expiresAt"].is_string());
    assert!(fixture["missingReasons"].is_array());
    assert!(cli_doc.contains("tx-preview/v1"));
    assert!(cli_doc.contains("tx-output/v2"));
    assert!(cli_doc.contains("\"status\":\"simulated\""));
    assert!(cli_doc.contains("\"status\":\"confirmed\""));
    assert_eq!(digest_fixture["domain"], "kamino-write-confirmation/v2");
    let vector = &digest_fixture["vectors"][0];
    let issued_at = vector["issuedAtMillis"].as_i64().expect("issuedAtMillis");
    let expires_at = vector["expiresAtMillis"].as_i64().expect("expiresAtMillis");
    assert_eq!(expires_at - issued_at, PREVIEW_TTL_MILLIS);
    assert!(cli_doc.contains("300000 ms"));

    // Exit codes for all eight statuses match the documented truth table.
    let wallet = WalletAddress::parse(WALLET).unwrap();
    let market = AccountId::new(MARKET);
    let obligation = Some(AccountId::new(OBLIGATION));
    let reserve = AccountId::new(RESERVE);
    let mint = MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string());
    let action = PositionAction::repay(40).unwrap();
    let digest = ConfirmationDigest::from_bytes([0xab; 32]);
    let expires_at = Timestamp::from_millis(1_700_000_300_000);
    let signature = SignatureBytes::from_bytes([7u8; 64]);
    let simulation = || {
        SimulationReceipt::new(
            UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap(),
            MessageDigest::from_bytes([1u8; 32]),
            Slot(42),
            SimulationOutcome::passed(Some(120_000)),
            Vec::new(),
        )
        .unwrap()
    };
    let build_report = |mode: PositionMode,
                        status: PositionStatus,
                        submitted: Option<bool>,
                        signature: Option<SignatureBytes>,
                        simulation: Option<SimulationReceipt>,
                        error: Option<PositionError>|
     -> PositionReport {
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            mode,
            status,
            submitted,
            signature,
            wallet.clone(),
            wallet.clone(),
            market.clone(),
            obligation.clone(),
            action,
            reserve.clone(),
            mint.clone(),
            vec![AccountMetaPlan::new(AccountId::new(WALLET), true, true).unwrap()],
            None,
            None,
            Vec::new(),
            None,
            simulation,
            Vec::new(),
            Some(digest),
            Some(expires_at),
            error,
            Some("Inspect the report next action.".to_string()),
            Vec::new(),
        )
        .unwrap()
    };
    let cases = [
        (
            PositionStatus::Simulated,
            build_report(
                PositionMode::Simulate,
                PositionStatus::Simulated,
                Some(false),
                None,
                Some(simulation()),
                None,
            ),
            0,
        ),
        (
            PositionStatus::Confirmed,
            build_report(
                PositionMode::Execute(digest),
                PositionStatus::Confirmed,
                Some(true),
                Some(signature),
                Some(simulation()),
                None,
            ),
            0,
        ),
        (
            PositionStatus::Refused,
            build_report(
                PositionMode::Simulate,
                PositionStatus::Refused,
                Some(false),
                None,
                None,
                Some(PositionError::NoDebt),
            ),
            1,
        ),
        (
            PositionStatus::SimulationFailed,
            build_report(
                PositionMode::Simulate,
                PositionStatus::SimulationFailed,
                Some(false),
                None,
                None,
                Some(PositionError::from_write(WriteErrorCode::SimulationFailed)),
            ),
            1,
        ),
        (
            PositionStatus::NeedsPreview,
            build_report(
                PositionMode::Simulate,
                PositionStatus::NeedsPreview,
                Some(false),
                None,
                None,
                Some(PositionError::PreviewUnavailable),
            ),
            1,
        ),
        (
            PositionStatus::Failed,
            build_report(
                PositionMode::Execute(digest),
                PositionStatus::Failed,
                Some(true),
                Some(signature),
                None,
                Some(PositionError::from_write(WriteErrorCode::SubmitRejected)),
            ),
            1,
        ),
        (
            PositionStatus::Rejected,
            build_report(
                PositionMode::Execute(digest),
                PositionStatus::Rejected,
                Some(false),
                None,
                None,
                Some(PositionError::from_write(WriteErrorCode::SubmitRejected)),
            ),
            1,
        ),
        (
            PositionStatus::Unknown,
            build_report(
                PositionMode::Execute(digest),
                PositionStatus::Unknown,
                None,
                Some(signature),
                None,
                Some(PositionError::from_write(WriteErrorCode::SubmitUnknown)),
            ),
            1,
        ),
    ];
    for (status, report, expected_exit) in cases {
        assert_eq!(
            report.status(),
            status,
            "report status must remain {:?}",
            status
        );
        assert_eq!(
            position_report_exit_code(&report),
            expected_exit,
            "documented exit code mismatch for {:?}",
            status
        );
    }
    // Syntax/help input boundary exit codes.
    assert_eq!(parse(&["help".to_string()], None).exit_code(), 0);
    assert_eq!(parse(&base_argv("repay"), None).exit_code(), 0);
    assert_eq!(parse(&[], None).exit_code(), 2);
    for required in ["exit 0", "exit 1", "exit 2"] {
        assert!(
            cli_doc.contains(required),
            "docs/cli.md must document {required}"
        );
    }
    // Docs state exact status -> exit mapping.
    for required in [
        "`simulated` and `confirmed` are `0`",
        "`refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, and `unknown` are `1`",
        "syntax/errors use `2`",
    ] {
        assert!(cli_doc.contains(required), "docs/cli.md missing {required}");
    }
}

#[test]
fn mainnet_smoke_stays_ignored_opt_in_and_simulation_only() {
    let source = read_repo("crates/host/cli/tests/mainnet_smoke.rs");
    let docs = docs_bundle();

    // All smoke tests are ignored and gated by the manual env opt-in.
    assert_eq!(
        source
            .matches(
                "#[ignore = \"requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1\"]"
            )
            .count(),
        4,
        "read-only, position simulation, Solana bridge simulation and Iris attestation smokes must all be #[ignore]"
    );
    assert!(
        source.contains("fn mainnet_smoke_query_returns_parsed_report_without_stub_failures()")
    );
    assert!(
        source.contains(
            "fn mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing()"
        )
    );
    assert!(source.contains("fn mainnet_solana_bridge_burn_simulation_smoke_is_read_only()"));
    assert!(source.contains("fn mainnet_iris_attestation_read_only_smoke_uses_required_headers()"));
    assert_eq!(
        source
            .matches("std::env::var(\"UNICLAVIGER_RUN_MAINNET_SMOKE\")")
            .count(),
        4,
        "all ignored smoke tests must gate on UNICLAVIGER_RUN_MAINNET_SMOKE=1"
    );
    assert!(source.contains(".as_deref()"));
    assert!(source.contains("!= Some(\"1\")"));

    // Simulation smoke never signs, sends or polls status; it only carries
    // the simulation observation labels.
    for forbidden_call in [
        ".send_transaction(",
        ".get_signature_statuses(",
        "position_broadcast",
        "position_sign_message",
        "position_signer_identity",
        "position_record_signature",
        "UNICLAVIGER_SIGNER_SOCKET",
    ] {
        assert!(
            !source.contains(forbidden_call),
            "mainnet smoke must not wire signer/send/status: {forbidden_call}"
        );
    }
    for required in [
        "status=incomplete_simulation",
        "status=simulation_failed",
        "status=passed",
        "SimulationOutcome::Passed",
        "sendTransaction",
        "getSignatureStatuses",
    ] {
        assert!(
            source.contains(required),
            "mainnet smoke missing observation marker {required:?}"
        );
    }
    assert!(source.contains("getMultipleAccounts"));
    assert!(!source.contains("\"getSlot\""));
    assert!(!source.contains("\"getBlockTime\""));
    // Only the passed branch prints the success line.
    let passed_position = source
        .find("SimulationOutcome::Passed")
        .expect("passed branch");
    let success_position = source
        .find("mainnet simulation smoke ok:")
        .expect("success line");
    assert!(
        success_position > passed_position,
        "success marker must appear only after the passed branch"
    );
    assert!(
        source.matches("mainnet simulation smoke ok:").count() == 1,
        "exactly one success line is allowed"
    );

    // Documentation states the smoke is manual-only, not CI, with the release
    // checklist manual-run requirement, and defines the observation labels.
    for required in [
        "UNICLAVIGER_RUN_MAINNET_SMOKE=1",
        "not CI; release checklist requires running the read-only bridge simulation smoke once manually and recording observation",
        "status=incomplete_simulation",
        "status=simulation_failed",
        "only `SimulationOutcome::Passed`",
        "no key reads, no signer connection, no signing, no sending",
    ] {
        assert!(
            docs.contains(required),
            "docs missing smoke rule {required:?}"
        );
    }
    // Injected manual-smoke observation vector check (pure offline labels).
    let labels = [
        "status=incomplete_simulation",
        "status=simulation_failed",
        "status=passed",
    ];
    let mut seen = 0;
    for label in labels {
        assert!(source.contains(label));
        assert!(docs.contains(label));
        seen += 1;
    }
    assert_eq!(seen, 3);
}

#[test]
fn scope_docs_state_limitations_unconfirmable_output_and_boundaries() {
    let readme = read_repo("README.md");
    let docs = read_repo("docs/position-scope.md");
    let public_docs = [
        read_repo("docs/cli.md"),
        read_repo("docs/security.md"),
        read_repo("README.md"),
    ]
    .join("\n");
    assert!(!docs.trim().is_empty());
    for required in [
        "Scope single-segment spot and single-segment TWAP",
        "scope-types 1.0.0",
        "HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ",
        "28,712",
        "598076dd0648b492",
        "Verified-market Scope execution allowlist",
        "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk",
        "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR",
        "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH",
        "PreviewExpiresIn300Seconds",
        "SimulationOnly",
        "ExecutionDisabled",
        "submitted=false",
        "signature=null",
        "confirmationDigest=null",
        "expiresAt=null",
        "nextAction=null",
        "missingReasons",
        "no stored preview digest",
        "no preview expiry",
        "no executable next action in this outcome",
        "transaction truth cannot be obtained",
        "lists gaps explicitly",
        "stale",
        "Farm",
        "no debt",
        "T48",
        "mainnet **unsigned simulation**",
        "withdraw-collateral --collateral-base-units 1000",
        "deposit-collateral --liquidity-base-units 100",
        "InsufficientAmount",
        "NoDebt",
        "NetValueRemainingTooSmall",
        "Real signing/sending/on-chain inclusion is unproven",
        "non-Scope plans",
        "reviewed production CLI entry point",
        "all Scope or stale/Farm restricted plans",
        "successful mainnet unsigned simulation does not mean real sending is verified",
        "synthetic: true",
        "position-scope-mainnet/replay",
        "T29",
        "Q/O/K",
        "ObligationStale",
        "T28",
        "no network",
        "no real keys",
        "UNICLAVIGER_RUN_MAINNET_SMOKE=1",
        "must not be treated as a successful simulation",
        "requested position `i`",
        "scope-types",
        "--simulate-only",
        "--execute --confirm-digest <64 hex>",
        "getMultipleAccounts",
        "getSlot",
        "getBlockTime",
        "real SPL Mint base-layout",
    ] {
        assert!(
            docs.contains(required),
            "docs/position-scope.md missing required rule {required:?}"
        );
    }
    assert!(
        readme.contains("docs/position-scope.md"),
        "README must link docs/position-scope.md"
    );
    assert!(readme.contains("Scope oracle pricing and simulation-only mode"));
    assert!(readme.contains("SimulationOnly"));
    assert!(readme.contains("ExecutionDisabled"));
    assert!(readme.contains("20 crates"));
    for required in [
        "T48",
        "mainnet **unsigned simulation**",
        "withdraw-collateral --collateral-base-units 1000",
        "deposit-collateral --liquidity-base-units 100",
        "InsufficientAmount",
        "NoDebt",
        "NetValueRemainingTooSmall",
        "Mainnet real signing/sending/on-chain inclusion is still unproven",
        "non-Scope plans",
        "Scope or stale/Farm restricted plans",
        "Successful mainnet unsigned simulation (T48) is not verified real signing/sending.",
    ] {
        assert!(
            public_docs.contains(required),
            "public docs missing mainnet limitation {required:?}"
        );
    }
    for forbidden in ["D1 B", "D2 A", "D3 A", "D4 A", "chairman"] {
        assert!(
            !public_docs.contains(forbidden),
            "public docs contain internal governance jargon {forbidden:?}"
        );
    }
    assert!(!readme.contains("real mainnet successful simulation remains unproven"));
    // Scope docs must not resurrect removed P0/TTY single-digest rules.
    for stale in [
        "P0 does not provide a real mainnet send flow",
        "TTY text mode requires entering the full digest to continue",
        "the report is `tx-output/v1`",
        "normalized to the mint layout required by the KLend snapshot",
        "mint layout normalized",
        "real mainnet successful simulation remains unproven",
        "mainnet success remains unproven",
    ] {
        assert!(!docs.contains(stale), "stale rule in Scope docs: {stale}");
    }
}

#[test]
fn scope_synthetic_replay_and_original_fixture_integrity_are_explicit() {
    let manifest = read_json("fixtures/klend/position/scope/cli/manifest.json");
    assert_eq!(manifest["synthetic"], Value::Bool(true));
    assert_eq!(manifest["fixtureSet"], "klend/position/scope/cli");
    assert_eq!(manifest["publicVector"]["wallet"], WALLET);
    assert_eq!(manifest["publicVector"]["market"], MARKET);
    assert_eq!(manifest["publicVector"]["obligation"], OBLIGATION);
    assert_eq!(manifest["publicVector"]["reserve"], RESERVE);
    assert_eq!(
        manifest["publicVector"]["scopeFeed"],
        "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH"
    );
    let cases = manifest["cases"].as_array().expect("manifest cases");
    assert_eq!(cases.len(), 4);
    let mut commands = Vec::new();
    for case in cases {
        let id = case["id"].as_str().expect("case id");
        commands.push(case["command"].as_str().unwrap().to_string());
        assert_eq!(case["amount"], "1000");
        assert_eq!(
            case["unit"],
            if id == "withdraw" {
                "collateral-base-units"
            } else {
                "liquidity-base-units"
            }
        );
        let fixture = read_json(&format!(
            "fixtures/{}",
            case["fixture"].as_str().expect("fixture path")
        ));
        assert_eq!(fixture["synthetic"], Value::Bool(true));
        assert_eq!(fixture["caseId"], id);
        assert_eq!(fixture["expected"]["status"], "simulated");
        assert_eq!(fixture["expected"]["submitted"], false);
        assert_eq!(fixture["expected"]["simulateTransactionCalls"], 1);
        assert_eq!(fixture["expected"]["warning"], "SimulationOnly");
        let argv = fixture["argv"].as_array().unwrap();
        assert!(argv.iter().any(|arg| arg == "--json"));
        assert!(argv.iter().any(|arg| arg == "1000"));
        assert!(
            argv.iter().any(|arg| arg == "--simulate-only"
                || arg == "--json"
                || arg == "0"
                || arg == "1000")
        );
        let exchanges = fixture["exchanges"].as_array().expect("exchanges");
        assert!(!exchanges.is_empty());
        let mut simulate = 0usize;
        let mut batch = 0usize;
        for exchange in exchanges {
            let method = exchange["method"].as_str().unwrap();
            assert!(matches!(
                exchange["transport"].as_str(),
                Some("read" | "tx")
            ));
            assert!(!matches!(
                method,
                "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
            ));
            if method == "simulateTransaction" {
                simulate += 1;
                assert_eq!(exchange["transport"], "tx");
                assert_eq!(exchange["params"][1]["sigVerify"], false);
                assert_eq!(exchange["params"][1]["replaceRecentBlockhash"], false);
                assert_eq!(exchange["params"][1]["commitment"], "confirmed");
                assert_eq!(
                    exchange["params"][1]["minContextSlot"],
                    fixture["slots"]["blockhashContextSlot"]
                );
                assert_eq!(exchange["result"]["value"]["err"], Value::Null);
            }
            if method == "getMultipleAccounts" {
                batch += 1;
                assert_eq!(exchange["transport"], "read");
                assert_eq!(exchange["params"][1]["commitment"], "confirmed");
                assert_eq!(exchange["params"][1]["encoding"], "base64");
                assert_eq!(
                    exchange["params"][1]["minContextSlot"],
                    fixture["slots"]["B"]
                );
            }
            if method == "getLatestBlockhash" {
                assert_eq!(
                    exchange["params"][0]["minContextSlot"],
                    fixture["slots"]["B"]
                );
            }
        }
        assert_eq!(simulate, 1, "{id}: exactly one synthetic simulate");
        assert_eq!(batch, 1, "{id}: exactly one final batch");
    }
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert!(commands.iter().any(|item| item == command));
    }

    // T29 originals: manifest hashes and original files are preserved unchanged;
    // the existing independent capture test verifies the actual SHA-256 bytes.
    let t29 = read_json("fixtures/rpc/position-scope-mainnet/manifest.json");
    for (name, expected) in [
        (
            "independent-exploration-capture.json",
            "3af1bfbe6f86ae18947fc61a4b483fbb37126425b85b66d7641be8071c92536e",
        ),
        (
            "scope-types-and-feed-decode.json",
            "d23ccb08e8d5596e09d853dd51a7b6a36b105ab629810b4538157315aa9aa50b",
        ),
    ] {
        assert_eq!(t29["originals"][name]["sha256"], expected);
        assert_eq!(t29["originals"][name]["copiedUnchanged"], true);
        assert!(
            workspace_root()
                .join("fixtures/rpc/position-scope-mainnet")
                .join(name)
                .is_file()
        );
    }
    assert!(
        read_repo("crates/host/cli/tests/position_scope_capture.rs")
            .contains("3af1bfbe6f86ae18947fc61a4b483fbb37126425b85b66d7641be8071c92536e")
    );
    assert!(
        read_repo("crates/host/cli/tests/position_replay.rs")
            .contains("t29_layered_final_gma_replays_q_o_k_without_splicing_old_cli")
    );

    // T28 original recordings remain separate and failed closed historically.
    let t28 = read_json("fixtures/rpc/position-mainnet/manifest.json");
    assert_eq!(t28["cases"].as_array().unwrap().len(), 4);
    for id in ["deposit_1000", "withdraw_1000", "repay_1000", "borrow_1000"] {
        let case = read_json(&format!("fixtures/rpc/position-mainnet/cases/{id}.json"));
        assert_eq!(case["expected"]["incompleteSimulation"], true);
        assert_eq!(case["expected"]["exitCode"], 1);
        assert_eq!(case["exchanges"].as_array().unwrap().len(), 12);
    }
}

#[test]
fn t47_stale_farm_docs_and_fixture_manifest_are_explicit() {
    let docs = read_repo("docs/position-stale-farm.md");
    let scope_docs = read_repo("docs/position-scope.md");
    let readme = read_repo("README.md");
    assert!(!docs.trim().is_empty());
    assert!(readme.contains("docs/position-stale-farm.md"));
    assert!(scope_docs.contains("position-stale-farm.md"));
    assert!(scope_docs.contains("stale/Farm simulation-only extension"));
    for required in [
        "Scope simulation-only path for existing positions",
        "SimulationOnly",
        "ExecutionDisabled",
        "stale",
        "Farm",
        "Explicit stale refresh safety conditions",
        "single-segment Scope",
        "no same-slot no-price rollback",
        "ALL_CHECKS",
        "RefreshObligation",
        "V2 main instruction",
        "UserState must already exist",
        "does no Init",
        "target debt farm",
        "Non-target stale Scope",
        "Standalone Farm operations are unsupported",
        "no standalone Farm support",
        "T48",
        "mainnet **unsigned simulation**",
        "withdraw-collateral --collateral-base-units 1000",
        "deposit-collateral --liquidity-base-units 100",
        "InsufficientAmount",
        "NoDebt",
        "NetValueRemainingTooSmall",
        "Real signing/sending/on-chain inclusion is unproven",
        "non-Scope plans",
        "reviewed production CLI entry point",
        "all Scope or stale/Farm restricted plans",
        "successful mainnet unsigned simulation does not mean real sending is verified",
        "real and synthetic never impersonate each other",
        "synthetic: true",
        "syntheticSimulationResponse",
        "explorationResponsesSynthetic",
        "position-farm-mainnet/replay",
        "fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json",
        "c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6",
        "T40",
        "T47",
        "T28",
        "T29",
        "T37",
        "T38",
        "getMultipleAccounts",
        "getAccountInfo",
        "simulateTransaction",
        "preview_files=0",
        "UNICLAVIGER_RUN_MAINNET_SMOKE=1",
        "UNICLAVIGER_SMOKE_OPERATION=withdraw",
        "UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS=1000",
        "UNICLAVIGER_SMOKE_OPERATION=deposit",
        "UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS=100",
        "not CI; release checklist requires running the read-only bridge simulation smoke once manually and recording observation",
        "exit0",
        "cargo test",
    ] {
        assert!(
            docs.contains(required),
            "docs/position-stale-farm.md missing required rule {required:?}"
        );
    }
    for stale_claim in [
        "mainnet successful simulation completed",
        "T47 runs mainnet RPC",
        "T47 proved mainnet success",
        "real mainnet successful simulation remains unproven",
        "mainnet success remains unproven",
        "stale and Farm do not require FarmState readback",
    ] {
        assert!(
            !docs.contains(stale_claim),
            "stale mainnet/claim in position-stale-farm docs: {stale_claim}"
        );
    }

    let t40 = read_json("fixtures/rpc/position-farm-mainnet/manifest.json");
    let t40_raw_sha = t40["originals"]["raw/farm-batch-capture.json"]["sha256"]
        .as_str()
        .expect("T40 raw capture SHA");
    assert_eq!(
        t40_raw_sha,
        "c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6"
    );
    let manifest = read_json("fixtures/klend/position/scope/farm-cli/manifest.json");
    assert_eq!(manifest["synthetic"], Value::Bool(true));
    assert_eq!(manifest["fixtureSet"], "klend/position/scope/farm-cli");
    assert_eq!(manifest["baseCaptureSha256"], t40_raw_sha);
    assert_eq!(
        manifest["rawCaptureSummarySha256"],
        "bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2"
    );
    let cases = manifest["cases"].as_array().expect("farm manifest cases");
    assert_eq!(cases.len(), 4);
    let mut commands = Vec::new();
    for case in cases {
        assert_eq!(case["synthetic"], Value::Bool(true));
        let id = case["id"].as_str().expect("case id");
        let command = case["command"].as_str().expect("command");
        commands.push(command.to_string());
        let fixture_key = case["fixture"].as_str().expect("fixture path");
        assert_eq!(
            fixture_key,
            format!("rpc/position-farm-mainnet/replay/{id}.json")
        );
        let fixture = read_json(&format!("fixtures/{fixture_key}"));
        assert_eq!(fixture["synthetic"], Value::Bool(true));
        assert_eq!(fixture["caseId"], id);
        assert_eq!(fixture["expected"]["status"], "simulated");
        assert_eq!(fixture["expected"]["exitCode"], 0);
        assert_eq!(fixture["expected"]["submitted"], false);
        assert_eq!(fixture["expected"]["simulateTransactionCalls"], 1);
        assert_eq!(fixture["expected"]["signerContacts"], 0);
        assert_eq!(fixture["expected"]["sendTransactionCalls"], 0);
        assert_eq!(fixture["expected"]["signatureStatusCalls"], 0);
        assert_eq!(fixture["expected"]["previewFiles"], 0);
        assert_eq!(fixture["expected"]["warning"], "SimulationOnly");
        assert_eq!(fixture["syntheticSimulationResponse"], Value::Bool(true));
        assert_eq!(fixture["explorationResponsesSynthetic"], Value::Bool(true));
        assert_eq!(fixture["baseCaptureSha256"], t40_raw_sha);
        assert!(
            fixture["trueRawBytes"]
                .as_str()
                .unwrap()
                .contains("unchanged T40 raw capture bytes")
        );
        assert!(
            fixture["simulationResponseNote"]
                .as_str()
                .unwrap()
                .contains("synthetic")
        );
        let argv = fixture["argv"].as_array().expect("argv");
        assert!(argv.iter().any(|arg| arg == "--json"));
        assert!(
            argv.iter()
                .any(|arg| arg == case["amount"].as_str().unwrap())
        );
        let exchanges = fixture["exchanges"].as_array().expect("exchanges");
        let mut simulate = 0usize;
        let mut batch = 0usize;
        for exchange in exchanges {
            let method = exchange["method"].as_str().expect("method");
            assert!(matches!(
                exchange["transport"].as_str(),
                Some("read" | "tx")
            ));
            assert!(!matches!(
                method,
                "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
            ));
            if method == "simulateTransaction" {
                simulate += 1;
                assert_eq!(exchange["transport"], "tx");
                assert_eq!(exchange["params"][1]["sigVerify"], false);
                assert_eq!(exchange["params"][1]["replaceRecentBlockhash"], false);
                assert_eq!(exchange["params"][1]["commitment"], "confirmed");
                assert_eq!(
                    exchange["params"][1]["minContextSlot"],
                    fixture["slots"]["blockhashContextSlot"]
                );
                assert_eq!(exchange["result"]["value"]["err"], Value::Null);
            }
            if method == "getMultipleAccounts" {
                batch += 1;
                assert_eq!(exchange["transport"], "read");
                assert_eq!(exchange["params"][1]["commitment"], "confirmed");
                assert_eq!(exchange["params"][1]["encoding"], "base64");
                assert_eq!(
                    exchange["params"][1]["minContextSlot"],
                    fixture["slots"]["F"]
                );
                assert_eq!(exchange["result"]["context"]["slot"], fixture["slots"]["B"]);
            }
            if method == "getLatestBlockhash" {
                assert_eq!(
                    exchange["params"][0]["minContextSlot"],
                    fixture["slots"]["B"]
                );
            }
        }
        assert_eq!(simulate, 1, "{id}: exactly one synthetic simulate");
        assert_eq!(batch, 1, "{id}: exactly one final batch");
    }
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert!(commands.iter().any(|item| item == command));
    }
    let refusals = manifest["refusalCases"].as_array().expect("refusal cases");
    assert_eq!(refusals.len(), 3);
    assert!(refusals.iter().any(|case| case["id"] == "early-refusal"
        && case["exitCode"] == 1
        && case["simulateTransactionCalls"] == 0));
    assert!(refusals.iter().any(|case| case["id"] == "simulation-failed"
        && case["exitCode"] == 1
        && case["simulateTransactionCalls"] == 1));
    assert!(refusals.iter().any(|case| case["id"] == "syntax-error"
        && case["exitCode"] == 2
        && case["simulateTransactionCalls"] == 0));
    for history in [
        "t28OriginalRecordings",
        "t29Originals",
        "t37Originals",
        "t38Originals",
        "t40Raw",
    ] {
        assert!(
            manifest["history"][history]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "T47 manifest missing history {history}"
        );
    }

    // Original capture hash evidence still guarded by the independent source tests.
    let farm_capture = read_repo("crates/host/cli/tests/position_farm_capture.rs");
    assert!(
        farm_capture.contains("c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6")
    );
    assert!(
        farm_capture.contains("bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2")
    );
    let scope_capture = read_repo("crates/host/cli/tests/position_scope_capture.rs");
    assert!(
        scope_capture.contains("3af1bfbe6f86ae18947fc61a4b483fbb37126425b85b66d7641be8071c92536e")
    );
    assert!(
        read_repo("crates/host/cli/tests/position_scope_cli.rs")
            .contains("t47_stale_farm_four_action_replay_default_and_simulate_only")
    );
    assert!(
        read_repo("crates/host/cli/tests/position_replay.rs")
            .contains("t47_t40_true_bytes_and_synthetic_simulation_replay_are_partitioned")
    );

    // Mainnet smoke explicitly checks and prints simulation success criteria,
    // rather than treating cargo exit 0 as success.
    let smoke = read_repo("crates/host/cli/tests/mainnet_smoke.rs");
    for required in [
        "mainnet simulation smoke checks:",
        "checks_passed=",
        "preview_files=",
        "position_report_exit_code",
        "report.signature().is_none()",
        "report.confirmation_digest().is_none()",
        "report.expires_at().is_none()",
        "report.next_action().is_none()",
        "SimulationOnly",
        "UNICLAVIGER_SMOKE_OPERATION",
        "UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS",
        "UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS",
        "cargo exit 0 is",
        "T47 does not run this ignored test",
    ] {
        assert!(
            smoke.contains(required),
            "mainnet_smoke missing explicit T47 check {required:?}"
        );
    }
}
