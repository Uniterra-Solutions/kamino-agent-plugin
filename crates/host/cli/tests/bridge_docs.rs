//! I11 bridge documentation, CLI, schema, signer and honest-limit consistency
//! checks. Counterexamples (stale six-skill texts, misleading claims) come
//! first, then required public statements are compared against the actual
//! bridge argv parser/help, `bridge-output/v1` schema/fixture, data constants,
//! Signer Host CLI source, and skill/validator layout.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uniclaviger_data::bridge::{
    BRIDGE_CONFIRMATION_DOMAIN, BRIDGE_OUTPUT_SCHEMA_VERSION, BRIDGE_PREVIEW_NAMESPACE,
    BRIDGE_PREVIEW_SCHEMA_VERSION, BRIDGE_PREVIEW_TTL_MILLIS, BRIDGE_TRANSFER_NAMESPACE,
    BRIDGE_TRANSFER_SCHEMA_VERSION,
};
use uniclaviger_data::signer::SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS;
use uniclaviger_terminal::{
    BridgeExecutionMode, BridgeParseOutcome, bridge_help_text, parse_bridge_argv,
};

const DIGEST: &str = "abababababababababababababababababababababababababababababababab";
const ETH_ADDR: &str = "0x1111111111111111111111111111111111111111";
const SOL_ADDR: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const EVM_HASH: &str = "0x1212121212121212121212121212121212121212121212121212121212121212";
const SOL_SIG: &str =
    "99eUso3aSbE9tqGSTXzo3TLfKb9RkMTURrHKQ1K7Zh3BbeqPevr5E1iCbpTjqHuTFLtfxTTD5ekfVuZFzQyEQf8";
const MESSAGE_ID: &str = "0303030303030303030303030303030303030303030303030303030303030303";
const ETH_TOKEN: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const ETH_SPENDER: &str = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d";
const ETH_DEFAULT: &str = "https://ethereum-rpc.publicnode.com";
const ARB_DEFAULT: &str = "https://arb1.arbitrum.io/rpc";
const IRIS_DEFAULT: &str = "https://iris-api.circle.com";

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
        "README.md",
        "CHANGELOG.md",
        "docs/README.md",
        "docs/bridge.md",
        "docs/cli.md",
        "docs/security.md",
        "docs/architecture.md",
        "docs/getting-started.md",
        "docs/agent-plugin.md",
        "docs/development.md",
        "docs/knowledge-base-index.md",
        "AGENTS.md",
        "docs/signing/README.md",
        "docs/signing/signer-host.md",
        "docs/signing/key-generation.md",
        "docs/signing/limits.md",
    ]
    .map(read_repo)
    .join("\n")
}

fn parse(argv: &[&str]) -> BridgeParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| (*value).to_string()).collect();
    parse_bridge_argv(&owned, None, None, None, None)
}

fn parsed_mode(argv: &[&str]) -> BridgeExecutionMode {
    match parse(argv) {
        BridgeParseOutcome::Parsed(command) => command.execution(),
        other => panic!("expected parsed bridge command for {argv:?}, got {other:?}"),
    }
}

fn document_commands() -> Vec<Vec<&'static str>> {
    vec![
        vec!["routes", "--json"],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "100",
            "--json",
        ],
        vec![
            "prepare",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            ETH_ADDR,
            "--recipient",
            SOL_ADDR,
            "--amount",
            "100",
            "--fee-bound",
            "0.5",
            "--json",
        ],
        vec![
            "approve",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            ETH_ADDR,
            "--token",
            ETH_TOKEN,
            "--spender",
            ETH_SPENDER,
            "--amount",
            "100",
            "--json",
        ],
        vec![
            "burn",
            "--source",
            "arbitrum-one",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            ETH_ADDR,
            "--recipient",
            SOL_ADDR,
            "--amount",
            "100",
            "--fee-bound",
            "0.5",
            "--mode",
            "fast",
            "--json",
        ],
        vec!["status", "--transfer-id", "transfer-0001", "--json"],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--tx-hash",
            EVM_HASH,
            "--json",
        ],
        vec![
            "status",
            "--source",
            "solana-mainnet-beta",
            "--tx-signature",
            SOL_SIG,
            "--message-id",
            MESSAGE_ID,
            "--json",
        ],
        vec!["resume", "--transfer-id", "transfer-0001", "--json"],
        vec!["reattest", "--transfer-id", "transfer-0001", "--json"],
        vec![
            "receive",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            SOL_ADDR,
            "--json",
        ],
    ]
}

#[test]
fn stale_six_skill_statements_and_bridge_misstatements_are_absent() {
    let all = docs_bundle();
    for stale in [
        "The same six skills install",
        "the six skills into the runtime",
        "all six skills under `capabilities.skills`",
        "six Agent Skills for pi agent",
        "listing all six skills",
        "the Muse manifest (version/name and all six skill entries)",
        "Install the six skills into pi",
        "Register the six skills",
        "Symlink the six skills",
        "where the six skills appear",
        "five-layer 20-crate map",
        "split into **20 crates**",
        "five-layer 20-crate architecture map",
        "tx-output/v2 carries bridge results",
        "bridge commands use `tx-output/v2`",
        "bridge uses `txt-output/v2`",
    ] {
        assert!(
            !all.contains(stale),
            "stale documentation statement survived: {stale:?}"
        );
    }
    for forbidden in [
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "seed phrase:",
        "api-key=topsecret",
        "private_key=",
    ] {
        assert!(
            !all.contains(forbidden),
            "documentation contains secret-like marker {forbidden:?}"
        );
    }
    // Old contracts are explicitly documented as unchanged.
    let cli = read_repo("docs/cli.md");
    let bridge = read_repo("docs/bridge.md");
    let public = format!("{cli}\n{bridge}\n{}", read_repo("README.md"));
    for required in [
        "tx-output/v2",
        "unchanged",
        "bind",
        "query",
        "positions",
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
        "position-previews/v2",
    ] {
        assert!(
            public.contains(required),
            "old contract missing {required:?}"
        );
    }
}

#[test]
fn bridge_commands_endpoints_and_modes_match_actual_parser_and_help() {
    let docs = read_repo("docs/bridge.md") + "\n" + &read_repo("docs/cli.md");
    let help = bridge_help_text();

    // All nine commands and documented syntax are accepted by the real parser.
    for argv in document_commands() {
        assert!(
            matches!(parse(&argv), BridgeParseOutcome::Parsed(_)),
            "documented bridge invocation failed to parse: {argv:?}"
        );
        assert_eq!(parse(&argv).exit_code(), 0);
    }
    for command in [
        "routes", "quote", "prepare", "approve", "burn", "status", "resume", "reattest", "receive",
    ] {
        assert!(
            docs.contains(command),
            "docs missing bridge command {command}"
        );
        assert!(
            help.contains(command),
            "help missing bridge command {command}"
        );
    }
    for token in [
        "--source",
        "--destination",
        "--payer",
        "--recipient",
        "--amount",
        "--fee-bound",
        "--mode",
        "--token",
        "--spender",
        "--transfer-id",
        "--tx-hash",
        "--tx-signature",
        "--message-id",
        "--json",
        "--simulate-only",
        "--execute --confirm-digest <64 hex>",
        "--help, -h",
    ] {
        assert!(docs.contains(token), "bridge docs missing option {token}");
        assert!(help.contains(token), "bridge help missing option {token}");
    }

    // Default and --simulate-only are identical; execute requires the exact pair.
    let base = [
        "burn",
        "--source",
        "ethereum-mainnet",
        "--destination",
        "solana-mainnet-beta",
        "--payer",
        ETH_ADDR,
        "--recipient",
        SOL_ADDR,
        "--amount",
        "100",
        "--fee-bound",
        "0.5",
    ];
    let default = parsed_mode(&base);
    assert_eq!(default, BridgeExecutionMode::Simulate);
    let mut simulate = base.to_vec();
    simulate.push("--simulate-only");
    assert_eq!(parsed_mode(&simulate), BridgeExecutionMode::Simulate);
    let mut execute = base.to_vec();
    execute.extend(["--execute", "--confirm-digest", DIGEST]);
    assert!(matches!(
        parsed_mode(&execute),
        BridgeExecutionMode::Execute(_)
    ));
    for rejected in [
        vec!["burn", "--execute"],
        vec!["burn", "--confirm-digest", DIGEST],
        vec![
            "burn",
            "--simulate-only",
            "--execute",
            "--confirm-digest",
            DIGEST,
        ],
        vec!["burn", "--yes"],
        vec!["burn", "--from-stdin"],
        vec!["burn", "--confirm-from-env"],
        vec!["routes", "--execute", "--confirm-digest", DIGEST],
        vec!["status", "--transfer-id", "transfer-0001", "--execute"],
        vec!["routes", "--rpc-url", "https://solana.invalid/rpc"],
        vec!["routes", "--config", "default"],
        vec!["routes", "--network", "mainnet-beta"],
        vec!["quote", "--source", "devnet"],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "arbitrum-one",
            "--amount",
            "1",
        ],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "0",
        ],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "10000000.000001",
        ],
        vec![
            "approve",
            "--source",
            "solana-mainnet-beta",
            "--destination",
            "ethereum-mainnet",
        ],
    ] {
        assert!(
            matches!(parse(&rejected), BridgeParseOutcome::Syntax(_)),
            "expected syntax rejection for {rejected:?}"
        );
        assert_eq!(parse(&rejected).exit_code(), 2);
    }
    assert!(matches!(
        parse(&["routes", "--help"]),
        BridgeParseOutcome::Help
    ));
    assert_eq!(parse(&["routes", "--help"]).exit_code(), 0);

    // Endpoint defaults and precedence match documented values.
    let routes = ["routes"];
    let default_parsed = match parse(&routes) {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("{other:?}"),
    };
    assert_eq!(default_parsed.ethereum_rpc_url(), ETH_DEFAULT);
    assert_eq!(default_parsed.arbitrum_rpc_url(), ARB_DEFAULT);
    assert_eq!(default_parsed.iris_url(), IRIS_DEFAULT);
    let owned = vec!["routes".to_string()];
    let resolved = parse_bridge_argv(
        &owned,
        Some("  https://env-eth.invalid/rpc  "),
        Some("   "),
        Some("https://env-iris.invalid"),
        None,
    );
    let parsed = match resolved {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("{other:?}"),
    };
    assert_eq!(parsed.ethereum_rpc_url(), "https://env-eth.invalid/rpc");
    assert_eq!(parsed.arbitrum_rpc_url(), ARB_DEFAULT);
    assert_eq!(parsed.iris_url(), "https://env-iris.invalid");
    let flag_wins = vec![
        "routes".to_string(),
        "--ethereum-rpc-url".to_string(),
        "https://flag-eth.invalid/rpc".to_string(),
    ];
    let parsed = match parse_bridge_argv(&flag_wins, Some("not-a-url"), None, None, None) {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("{other:?}"),
    };
    assert_eq!(parsed.ethereum_rpc_url(), "https://flag-eth.invalid/rpc");
    for (argv, env_eth, env_arb, env_iris) in [
        (
            vec!["routes", "--ethereum-rpc-url", "ftp://bad"],
            Some("https://ok"),
            None,
            None,
        ),
        (vec!["routes"], Some("not a url"), Some("https://ok"), None),
        (vec!["routes"], Some("https://ok"), Some("not a url"), None),
        (
            vec!["routes"],
            Some("https://ok"),
            None,
            Some("https://bad#frag"),
        ),
    ] {
        let owned: Vec<String> = argv.iter().map(|value| (*value).to_string()).collect();
        let outcome = parse_bridge_argv(&owned, env_eth, env_arb, env_iris, None);
        assert!(matches!(outcome, BridgeParseOutcome::Syntax(_)));
        assert_eq!(outcome.exit_code(), 2);
    }

    for required in [
        "ethereum-mainnet",
        "arbitrum-one",
        "solana-mainnet-beta",
        "--ethereum-rpc-url",
        "UNICLAVIGER_ETHEREUM_RPC_URL",
        ETH_DEFAULT,
        "--arbitrum-rpc-url",
        "UNICLAVIGER_ARBITRUM_RPC_URL",
        ARB_DEFAULT,
        "--iris-url",
        "UNICLAVIGER_IRIS_URL",
        IRIS_DEFAULT,
        "flag > environment variable > public default",
        "first non-blank",
        "never falls back",
        "no generic `--rpc-url` alias",
        "never participate",
        "Public RPC",
        "public address and transaction intent",
        "rate limiting",
    ] {
        assert!(
            docs.contains(required),
            "bridge docs missing endpoint rule {required:?}"
        );
    }
    assert!(help.contains("--ethereum-rpc-url"));
    assert!(help.contains("UNICLAVIGER_ETHEREUM_RPC_URL"));
    assert!(help.contains("--arbitrum-rpc-url"));
    assert!(help.contains("UNICLAVIGER_ARBITRUM_RPC_URL"));
    assert!(help.contains("--iris-url"));
    assert!(help.contains("UNICLAVIGER_IRIS_URL"));
    assert!(help.contains("public RPC"));
    assert!(help.contains("never"));
}

#[test]
fn bridge_schema_constants_fixture_and_exit_codes_match_docs() {
    let schema = read_json("contracts/bridge/bridge-output-v1.schema.json");
    let fixture = read_json("fixtures/transactions/bridge-output.json");
    let cli = read_repo("docs/cli.md");
    let bridge = read_repo("docs/bridge.md");
    let docs = format!("{cli}\n{bridge}");

    assert_eq!(BRIDGE_OUTPUT_SCHEMA_VERSION, "bridge-output/v1");
    assert_eq!(
        BRIDGE_CONFIRMATION_DOMAIN,
        "uniclaviger-bridge-confirmation/v1"
    );
    assert_eq!(BRIDGE_PREVIEW_TTL_MILLIS, 300_000);
    assert_eq!(BRIDGE_TRANSFER_SCHEMA_VERSION, "bridge-transfer/v1");
    assert_eq!(BRIDGE_PREVIEW_SCHEMA_VERSION, "bridge-preview/v1");
    assert_eq!(BRIDGE_TRANSFER_NAMESPACE, "bridge-transfers/v1");
    assert_eq!(BRIDGE_PREVIEW_NAMESPACE, "bridge-previews/v1");
    assert_eq!(SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS, 300_000);

    assert_eq!(
        schema["properties"]["schemaVersion"]["const"],
        "bridge-output/v1"
    );
    assert_eq!(
        schema["properties"]["command"]["enum"],
        serde_json::json!([
            "routes", "quote", "prepare", "approve", "burn", "status", "resume", "reattest",
            "receive"
        ])
    );
    assert_eq!(
        schema["properties"]["stepResult"]["enum"],
        serde_json::json!([
            "simulated",
            "confirmed",
            "refused",
            "simulation_failed",
            "needs_preview",
            "failed",
            "rejected",
            "pending",
            "unknown",
            "completed"
        ])
    );
    assert_eq!(
        schema["properties"]["submitted"]["enum"],
        serde_json::json!(["false", "true", "unknown"])
    );
    assert_eq!(
        schema["properties"]["nextStep"]["enum"],
        serde_json::json!([
            "fix_input",
            "precheck",
            "quote",
            "approve",
            "burn",
            "wait_for_attestation",
            "request_reattestation",
            "receive",
            "resume",
            "check_status",
            "manual_intervention",
            "complete",
            null
        ])
    );
    let required: Vec<&str> = schema["required"]
        .as_array()
        .expect("required array")
        .iter()
        .map(|value| value.as_str().expect("required field"))
        .collect();
    assert_eq!(
        required,
        vec![
            "schemaVersion",
            "command",
            "stepResult",
            "submitted",
            "transferStatus",
            "transferId",
            "route",
            "mode",
            "amount",
            "quote",
            "sourceTx",
            "destinationTx",
            "messageId",
            "attestation",
            "confirmationDigest",
            "expiresAt",
            "nextStep",
            "error",
            "warnings",
            "missingReasons",
            "observedAt",
        ]
    );
    assert_eq!(fixture["schemaVersion"], "bridge-output/v1");
    assert_ne!(fixture["schemaVersion"], "tx-output/v2");
    for field in &required {
        assert!(
            fixture.get(*field).is_some(),
            "fixture missing required bridge field {field}"
        );
        assert!(
            docs.contains(field),
            "bridge docs missing bridge-output/v1 field {field}"
        );
    }
    for field in [
        "stepResult",
        "submitted",
        "transferStatus",
        "transferId",
        "sourceTx",
        "destinationTx",
        "attestation",
        "confirmationDigest",
        "expiresAt",
        "nextStep",
        "missingReasons",
        "observedAt",
    ] {
        assert!(
            cli.contains(field),
            "docs/cli.md missing bridge field {field}"
        );
    }
    for status in [
        "precheck",
        "quoted",
        "approve_needed",
        "approve_skipped",
        "approve_simulated",
        "approve_confirmed",
        "burn_simulated",
        "burn_confirmed",
        "burn_failed",
        "burn_unknown",
        "attestation_pending",
        "attestation_expired",
        "attestation_ready",
        "receive_simulated",
        "receive_confirmed",
        "receive_failed",
        "receive_unknown",
        "submit_unknown",
        "completed",
        "manual_intervention",
        "failed",
        "rejected",
    ] {
        assert!(
            bridge.contains(status),
            "bridge docs missing transferStatus {status}"
        );
    }
    for next in [
        "fix_input",
        "precheck",
        "quote",
        "approve",
        "burn",
        "wait_for_attestation",
        "request_reattestation",
        "receive",
        "resume",
        "check_status",
        "manual_intervention",
        "complete",
    ] {
        assert!(bridge.contains(next), "bridge docs missing nextStep {next}");
    }
    for required in [
        "bridge-output/v1",
        "never `tx-output/v2`",
        "tx-output/v2",
        "submitted",
        "`\"false\"`",
        "`\"true\"`",
        "`\"unknown\"`",
        "missingReasons",
        "exact decimal strings",
        "`0`: valid query",
        "`1`: business failure",
        "`2`: syntax error",
        "stderr only",
        "stepResult",
        "transferStatus",
        "never filled with zero",
        "sensitive-output scanning",
        "uniclaviger-bridge-confirmation/v1",
        "300000 ms",
        "300 seconds",
        "expiresAt = issuedAt + 300000 ms",
        "Immutable previews",
        "current_preview_digest",
        "record-revision CAS",
        "bridge-previews/v1",
        "bridge-transfers/v1",
        "needs_preview",
        "at most one claim and one signature",
    ] {
        assert!(
            docs.contains(required),
            "bridge docs missing output rule {required:?}"
        );
    }

    // Submit/simulation diagnostics stay additively synchronized between the
    // schema, public docs and the real read-only EVM fixture validator.
    let diagnostic_props = &schema["$defs"]["simulationDiagnostics"]["properties"];
    for category in [
        "rpc_rejected",
        "http_rejected",
        "transport_error",
        "timeout",
        "local_validation",
        "precondition",
        "program_rejected",
        "malformed_response",
    ] {
        assert!(
            diagnostic_props["category"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == category),
            "schema missing diagnostic category {category}"
        );
        assert!(
            docs.contains(category),
            "bridge docs missing diagnostic category {category}"
        );
    }
    assert!(diagnostic_props.get("rpcErrorData").is_some());
    assert!(docs.contains("rpcErrorData"));
    assert!(docs.contains("validate_evm_submit_fixtures.py"));
    assert!(docs.contains("eventFrozenSignedBytes"));
    assert!(docs.contains("submit_rejected"));

    // Old tx-output/v2 schema remains unchanged and independent.
    let position_schema = read_json("contracts/position/tx-output-v2.schema.json");
    assert_eq!(
        position_schema["properties"]["schemaVersion"]["const"],
        "tx-output/v2"
    );
    assert_eq!(
        position_schema["properties"]["command"]["enum"],
        serde_json::json!([
            "deposit-collateral",
            "withdraw-collateral",
            "repay",
            "borrow"
        ])
    );
    assert!(
        !schema["properties"]["command"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "bind" || value == "query" || value == "repay")
    );

    // I31b: terminal owns the single bridge-output/v1 projection; Host has no
    // hosted_exit_code duplicate and data carries no report wire-label mappings.
    let bridge_cli_source = read_repo("crates/host/cli/src/bridge_cli.rs");
    let bridge_host = read_repo("crates/host/cli/src/host/bridge.rs");
    let bridge_data = read_repo("crates/data/shared/src/bridge.rs");
    let bridge_output = read_repo("crates/plugins/terminal/src/bridge_output.rs");
    let terminal_lib = read_repo("crates/plugins/terminal/src/lib.rs");
    assert!(!bridge_cli_source.contains("hosted_exit_code"));
    assert!(bridge_cli_source.contains("outcome.exit_code"));
    assert!(bridge_host.contains("uniclaviger_terminal::BridgeReportProjectionTask::run"));
    assert!(bridge_host.contains("uniclaviger_terminal::bridge_report_exit_code"));
    assert!(bridge_output.contains("fn render_bridge_json("));
    assert!(bridge_output.contains("fn render_bridge_text("));
    assert!(bridge_output.contains("pub fn bridge_report_exit_code("));
    for label in [
        "fn command_label(",
        "fn step_result_label(",
        "fn submitted_label(",
        "fn transfer_status_label(",
        "fn next_step_label(",
        "fn stage_label(",
        "fn reason_code_label(",
        "fn currency_label(",
        "fn attestation_status_label(",
        "fn diagnostic_category_label(",
    ] {
        assert!(
            bridge_output.contains(label),
            "terminal bridge projection missing {label}"
        );
    }
    assert!(terminal_lib.contains("fn contains_sensitive_bridge_material("));
    assert!(!bridge_output.contains("fn format_timestamp("));
    assert!(!bridge_output.contains("fn contains_sensitive_material("));
    for removed_mapping in [
        "impl BridgeCommand {",
        "impl BridgeStepResult {",
        "impl BridgeTransferStatus {",
        "impl BridgeNextStep {",
        "impl BridgeStage {",
        "impl UnknownReasonCode {",
        "impl NativeCurrency {",
        "impl IrisAttestationStatus {",
        "impl SubmittedState {",
        "impl BridgeSimulationDiagnosticCategory {",
    ] {
        assert!(
            !bridge_data.contains(removed_mapping),
            "bridge data still owns report mapping {removed_mapping}"
        );
    }
    for retired_projection in [
        "report.command().as_str()",
        "report.step_result().as_str()",
        "report.transfer_status().as_str()",
        "report.submitted().as_str()",
        "error.stage().as_str()",
        "diagnostics.category().as_str()",
    ] {
        assert!(
            !bridge_output.contains(retired_projection),
            "bridge output still duplicates data report mapping {retired_projection}"
        );
    }
}

#[test]
fn dual_slot_signer_ephemeral_event_account_and_skills_match_actual_sources() {
    let docs = docs_bundle();
    let signer_main = read_repo("crates/host/signer/src/main.rs");
    let signer_data = read_repo("crates/data/shared/src/signer.rs");
    let bridge_data = read_repo("crates/data/shared/src/bridge.rs");
    let openssl_lib = read_repo("crates/plugins/openssl-signer/src/lib.rs");

    for flag in [
        "--evm-key",
        "--evm-public-key",
        "--evm-address",
        "--slot",
        "solana_ed25519",
        "evm_ecdsa",
        "serve",
        "unlock",
        "lock",
        "status",
    ] {
        assert!(
            signer_main.contains(flag),
            "Signer Host source missing {flag}"
        );
        assert!(docs.contains(flag), "docs missing signer token {flag}");
    }
    for token in [
        "SIGNER_PROTOCOL_VERSION",
        "SIGNER_PROTOCOL_VERSION_V2",
        "SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS",
        "SignerKeySlot",
        "SignerCapability",
        "SignerSlotPublicIdentity",
        "SignerEventAccountCapability",
        "SignerAllocateEventAccountRequest",
        "SignerSignEventAccountRequest",
        "EventAccountBindingMismatch",
    ] {
        assert!(signer_data.contains(token), "signer data missing {token}");
    }
    for token in [
        "BRIDGE_CONFIRMATION_DOMAIN",
        "BRIDGE_PREVIEW_TTL_MILLIS",
        "BRIDGE_TRANSFER_NAMESPACE",
        "BRIDGE_PREVIEW_NAMESPACE",
        "current_preview_digest",
        "preview_history",
    ] {
        assert!(bridge_data.contains(token), "bridge data missing {token}");
    }
    assert!(openssl_lib.contains("GenerateEventKeyTask"));
    assert!(openssl_lib.contains("GenerateHandleTask"));
    assert!(!openssl_lib.contains("pub fn generate_event_account_key("));
    assert!(!openssl_lib.contains("pub fn random_event_account_handle("));
    assert!(openssl_lib.contains("UnlockSecondaryTask"));
    assert!(openssl_lib.contains("SignDigestTask"));
    assert!(!openssl_lib.contains("pub fn sign_evm_digest("));

    for required in [
        "solana_ed25519",
        "evm_ecdsa",
        "Ed25519",
        "secp256k1",
        "separate encrypted key files",
        "separate key files",
        "unlocking one slot never authorizes the other",
        "Unlocking one slot never authorizes the other",
        "v1",
        "v2",
        "protocol version 2",
        "encrypted PKCS#8",
        "plaintext/unencrypted",
        "no secret",
        "never enter the CLI",
        "control socket",
        "sign socket",
        "ephemeral Solana event-account capability",
        "Ephemeral Solana event-account",
        "one-time",
        "in-memory",
        "300000 ms",
        "not a signer slot",
        "not a slot",
        "cannot sign arbitrary digests",
        "EVM requests",
        "no persistent event key",
        "never leaves Signer Host memory",
        "P0 does not reclaim",
        "manual guidance only",
        "legacy single-key",
        "omitting `--slot`",
        "does not unlock the EVM slot",
    ] {
        assert!(
            docs.contains(required),
            "docs missing dual-slot/event-account rule {required:?}"
        );
    }
    let bridge_doc = read_repo("docs/bridge.md");
    let signing_readme = read_repo("docs/signing/README.md");
    let signer_host = read_repo("docs/signing/signer-host.md");
    let keygen = read_repo("docs/signing/key-generation.md");
    let limits = read_repo("docs/signing/limits.md");
    for (label, text) in [
        ("docs/bridge.md", &bridge_doc),
        ("docs/signing/README.md", &signing_readme),
        ("docs/signing/signer-host.md", &signer_host),
        ("docs/signing/key-generation.md", &keygen),
        ("docs/signing/limits.md", &limits),
    ] {
        assert!(
            text.contains("solana_ed25519") && text.contains("evm_ecdsa"),
            "{label} missing dual-slot names"
        );
        assert!(
            text.contains("encrypted")
                && (text.contains("plaintext") || text.contains("unencrypted")),
            "{label} missing encrypted/no-plaintext key rule"
        );
        assert!(
            text.contains("event-account") || text.contains("event account"),
            "{label} missing ephemeral event account rule"
        );
    }

    // Twelve skills and validator expectations are synchronized.
    let skill_names = [
        "uniclaviger-install",
        "uniclaviger-account-binding",
        "uniclaviger-portfolio",
        "uniclaviger-collateral",
        "uniclaviger-debt",
        "uniclaviger-signer",
        "uniclaviger-bridge-precheck",
        "uniclaviger-bridge-approve",
        "uniclaviger-bridge-burn",
        "uniclaviger-bridge-status",
        "uniclaviger-bridge-resume",
        "uniclaviger-bridge-receive",
    ];
    let agent_plugin = read_repo("docs/agent-plugin.md");
    let validator = read_repo("scripts/validate-agent-plugin.py");
    let readme = read_repo("README.md");
    for skill in skill_names {
        assert!(
            workspace_root()
                .join("skills")
                .join(skill)
                .join("SKILL.md")
                .is_file(),
            "missing skill {skill}"
        );
        assert!(
            agent_plugin.contains(skill),
            "docs/agent-plugin.md missing skill {skill}"
        );
        assert!(
            validator.contains(&format!("\"{skill}\"")),
            "validator missing skill {skill}"
        );
    }
    for required in [
        "twelve skills",
        "all twelve",
        "six Kamino/signer skills and six cross-chain bridge skills",
        "exactly the twelve expected skills",
    ] {
        assert!(
            agent_plugin.contains(required),
            "agent-plugin docs missing {required:?}"
        );
    }
    assert!(readme.contains("twelve Agent Skills"));
    assert!(readme.contains("six bridge skills") || readme.contains("six bridge"));
    assert!(validator.contains("12 skills"));
    for required in [
        "uniclaviger-bridge-precheck",
        "uniclaviger-bridge-approve",
        "uniclaviger-bridge-burn",
        "uniclaviger-bridge-status",
        "uniclaviger-bridge-resume",
        "uniclaviger-bridge-receive",
        "never triggers a new burn/approve",
        "status/resume never trigger a new burn/approve",
        "public RPC disclosure",
        "never ask for keys/seed phrases/passphrases",
    ] {
        assert!(
            agent_plugin.contains(required) || docs.contains(required),
            "docs missing skill boundary {required:?}"
        );
    }
}

#[test]
fn architecture_crate_map_knowledge_base_and_honest_limits_are_synchronized() {
    let architecture = read_repo("docs/architecture.md");
    let root_agents = read_repo("AGENTS.md");
    let kb_index = read_repo("docs/knowledge-base-index.md");
    let development = read_repo("docs/development.md");
    let readme = read_repo("README.md");
    let bridge = read_repo("docs/bridge.md");
    let security = read_repo("docs/security.md");
    let cli = read_repo("docs/cli.md");
    let public = format!("{bridge}\n{security}\n{cli}\n{readme}");

    for text in [&architecture, &root_agents] {
        assert!(text.contains("23 crates"), "crate count not updated to 23");
    }
    for crate_name in [
        "crates/components/bridge-transfer",
        "crates/plugins/cctp",
        "crates/plugins/evm",
        "crates/plugins/solana-cctp",
    ] {
        assert!(
            architecture.contains(crate_name),
            "architecture missing crate {crate_name}"
        );
        assert!(
            root_agents.contains(crate_name),
            "root AGENTS missing crate {crate_name}"
        );
    }
    for stale_path in [
        "crates/data/shared/AGENTS.md",
        "crates/components/bridge-transfer/AGENTS.md",
        "crates/plugins/terminal/AGENTS.md",
        "crates/plugins/cctp/AGENTS.md",
        "crates/plugins/evm/AGENTS.md",
        "crates/plugins/solana-cctp/AGENTS.md",
        "crates/plugins/signer-client/AGENTS.md",
        "crates/plugins/openssl-signer/AGENTS.md",
        "crates/plugins/store/AGENTS.md",
        "crates/host/signer/AGENTS.md",
        "crates/host/cli/AGENTS.md",
    ] {
        assert!(
            root_agents.contains(stale_path),
            "root AGENTS must honestly list stale knowledge-base file {stale_path}"
        );
        assert!(
            kb_index.contains("stale") || kb_index.contains("pending"),
            "knowledge-base index must state generated bridge tables are stale/pending"
        );
        assert!(
            development.contains("stale") || development.contains("pending"),
            "development guide must state generated bridge tables are stale/pending"
        );
    }
    assert!(
        !root_agents.contains("crates/components/task-contract"),
        "root AGENTS must not list the withdrawn task-contract crate"
    );
    assert!(!root_agents.contains("All 23 workspace members have `AGENTS.md`"));
    assert!(!kb_index.contains("all 20 members have `AGENTS.md`"));
    let terminal_agents = read_repo("crates/plugins/terminal/AGENTS.md");
    assert!(terminal_agents.contains("bridge_input.rs"));
    assert!(terminal_agents.contains("bridge_output.rs"));
    assert!(terminal_agents.contains("650 branch rows / 81 test rows"));
    assert!(!terminal_agents.contains("278 added candidates"));
    assert!(terminal_agents.contains("stale"));
    assert!(terminal_agents.contains("Generated branch-table status"));

    for required in [
        "Ethereum Mainnet",
        "Arbitrum One",
        "Solana mainnet-beta",
        "native USDC",
        "CCTP",
        "routes",
        "quote",
        "prepare",
        "approve",
        "burn",
        "status",
        "resume",
        "reattest",
        "receive",
        "USDC.e",
        "same-chain",
        "EVM-to-EVM",
        "other bridges",
        "arbitrary messages/hooks/contract calls",
        "automatic ATA creation",
        "rent reclamation",
        "automatic allowance cleanup",
        "multi-transfer history UI",
        "timed notifications",
        "no refund",
        "arrival",
        "unproven",
        "post-launch",
        "release gate",
        "mainnet real signing",
        "sending",
        "on-chain inclusion",
        "actual destination receive",
        "public RPC",
        "P0 does not reclaim",
        "P0 does not create ATAs",
        "no persistent event key",
        "immutable",
        "current pointer",
        "300 seconds",
        "only execution authority",
        "not user consent",
    ] {
        assert!(
            public.contains(required),
            "public bridge docs missing honest-limit/exclusion rule {required:?}"
        );
    }
    for forbidden in [
        "bridge mainnet success is verified",
        "mainnet real bridge signing is proven",
        "public RPC stability is guaranteed",
        "refund is guaranteed",
        "arrival time is guaranteed",
    ] {
        assert!(
            !public.contains(forbidden),
            "public docs make unverified claim {forbidden:?}"
        );
    }
}
