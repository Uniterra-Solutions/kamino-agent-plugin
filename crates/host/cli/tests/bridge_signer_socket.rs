mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use uniclaviger_terminal::parse_bridge_argv;

const SOL_PAYER: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const DIGEST: &str = "abababababababababababababababababababababababababababababababab";

fn resolved_signer_socket(
    argv: &[String],
    env_signer_socket: Option<&str>,
) -> Result<Option<String>, &'static str> {
    match parse_bridge_argv(argv, None, None, None, env_signer_socket) {
        uniclaviger_terminal::BridgeParseOutcome::Parsed(parsed) => Ok(parsed
            .signer_socket()
            .map(|socket| socket.as_str().to_string())),
        uniclaviger_terminal::BridgeParseOutcome::Syntax(error) => Err(error.message()),
        uniclaviger_terminal::BridgeParseOutcome::Help => Err("help"),
    }
}

fn execute_receive_argv() -> Vec<String> {
    vec![
        "receive".into(),
        "--transfer-id".into(),
        "transfer-0001".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        SOL_PAYER.into(),
        "--execute".into(),
        "--confirm-digest".into(),
        DIGEST.into(),
        "--json".into(),
    ]
}

#[test]
fn bridge_signer_socket_flag_overrides_env_and_execute_only_env_is_ignored_in_simulate() {
    let mut flag_argv = execute_receive_argv();
    flag_argv.extend([
        "--signer-socket".to_string(),
        "/tmp/flag-sign.sock".to_string(),
    ]);
    let resolved =
        resolved_signer_socket(&flag_argv, Some("/tmp/env-sign.sock")).expect("flag resolves");
    assert_eq!(resolved.unwrap(), "/tmp/flag-sign.sock");

    let env_only = resolved_signer_socket(&execute_receive_argv(), Some("/tmp/env-sign.sock"))
        .expect("env resolves");
    assert_eq!(env_only.unwrap(), "/tmp/env-sign.sock");

    let simulate_argv: Vec<String> = vec![
        "receive".into(),
        "--transfer-id".into(),
        "transfer-0001".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        SOL_PAYER.into(),
        "--json".into(),
    ];
    assert_eq!(
        resolved_signer_socket(&simulate_argv, Some("/tmp/env-sign.sock")).unwrap(),
        None
    );
    assert_eq!(
        resolved_signer_socket(
            &simulate_argv,
            Some("relative-but-ignored-in-simulate.sock")
        )
        .unwrap(),
        None
    );
}

#[test]
fn bridge_signer_socket_grammar_errors_exit_2_and_execute_flag_precedes_invalid_env() {
    let mut h = BridgeHarness::new("bridge-signer-grammar");
    let mut missing_value = execute_receive_argv();
    missing_value.push("--signer-socket".into());
    let mut invalid_flag = execute_receive_argv();
    invalid_flag.extend(["--signer-socket".into(), "relative.sock".into()]);
    let mut duplicate_flag = execute_receive_argv();
    duplicate_flag.extend([
        "--signer-socket".into(),
        "/tmp/first.sock".into(),
        "--signer-socket".into(),
        "/tmp/second.sock".into(),
    ]);
    let simulate_invalid_flag = vec![
        "routes".to_string(),
        "--json".to_string(),
        "--signer-socket".to_string(),
        "relative.sock".to_string(),
    ];
    let cases = [
        (missing_value, "missing signer socket path"),
        (invalid_flag, "invalid signer socket path"),
        (duplicate_flag, "duplicate option"),
    ];
    for (argv, expected) in cases {
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        let (code, output) = outcome_parts(h.run_env_signer(&refs, None, None, None, None));
        assert_eq!(code, 2);
        assert_eq!(output, expected);
    }
    let refs: Vec<&str> = simulate_invalid_flag.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run_env_signer(&refs, None, None, None, None));
    assert_eq!(code, 2);
    assert_eq!(output, "invalid signer socket path");
    assert!(
        simulate_invalid_flag
            .iter()
            .any(|arg| arg == "relative.sock")
    );
    h.signer.assert_zero_contact();

    // Execute with only an invalid env path is a syntax error.
    let execute_env = execute_receive_argv();
    let refs: Vec<&str> = execute_env.iter().map(String::as_str).collect();
    let (code, output) =
        outcome_parts(h.run_env_signer(&refs, None, None, None, Some("relative.sock")));
    assert_eq!(code, 2);
    assert_eq!(output, "invalid signer socket path");

    // Execute with a valid flag ignores an invalid env candidate (flag precedence).
    let mut flag_argv = execute_receive_argv();
    flag_argv.extend(["--signer-socket".into(), "/tmp/flag-sign.sock".into()]);
    let refs: Vec<&str> = flag_argv.iter().map(String::as_str).collect();
    let (code, output) =
        outcome_parts(h.run_env_signer(&refs, None, None, None, Some("relative.sock")));
    assert_eq!(code, 1, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["schemaVersion"], "bridge-output/v1");
    assert_ne!(value["error"]["code"], "invalid_input");
    h.signer.assert_zero_contact();
}

#[test]
fn bridge_simulation_and_read_only_ignore_env_and_never_contact_signer() {
    let mut h = BridgeHarness::new("bridge-signer-sim");
    let (code, output) = outcome_parts(h.run_env_signer(
        &["routes", "--json"],
        None,
        None,
        None,
        Some("relative.sock"),
    ));
    assert_eq!(code, 0, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "routes");

    // A valid execute-only flag on a simulate command is syntactically valid
    // but is ignored and never opens/contacts the signer.
    let argv = [
        "receive",
        "--transfer-id",
        "transfer-0001",
        "--destination",
        "solana-mainnet-beta",
        "--payer",
        SOL_PAYER,
        "--signer-socket",
        "/tmp/never-opened.sock",
        "--json",
    ];
    let (code, output) =
        outcome_parts(h.run_env_signer(&argv, None, None, None, Some("relative.sock")));
    assert_eq!(code, 1, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["schemaVersion"], "bridge-output/v1");
    h.signer.assert_zero_contact();
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 0);
}

#[test]
fn bridge_cli_consumes_runtime_resource_ids_and_signer_handles_without_minting() {
    fn collect(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let relative = path
                    .strip_prefix(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((relative, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    for (name, text) in &files {
        assert!(
            !text.contains("SignerEventAccountHandle::parse(")
                && !text.contains("format!(\"event-"),
            "CLI Host must consume runtime/signer-issued handles only: {name}"
        );
        assert!(
            !text.contains("RuntimeNow::RuntimeNow")
                && !text.contains("transfer_id_for_transfer(")
                && !text.contains("transfer_id_for_approve("),
            "scattered bridge resource-id concatenation remains: {name}"
        );
    }
    let write = files
        .iter()
        .find(|(name, _)| name == "host/bridge_write.rs")
        .map(|(_, text)| text)
        .expect("bridge write source present");
    assert!(write.contains("deps.signer.allocate_event_account(&allocation_request)?"));
    assert!(write.contains("allocation.handle().clone()"));
    assert!(!write.contains("Handle::parse"));
    assert!(!write.contains("event-fake-"));
    for removed in [
        "signer returned a mismatched event account capability",
        "event account capability does not match this transfer burn step",
        "event account capability does not match the frozen burn message",
        "signer returned a mismatched event account signature binding",
        "validate_against_request(&event_request)",
        "event_signed.event_public_key() != allocation.event_public_key()",
    ] {
        assert!(
            !write.contains(removed),
            "CLI Host must not keep a duplicate event-account capability state copy: {removed}"
        );
    }
    // v2 request slot/scheme/capability come from the mapped signer chain's
    // key slot, and identity reply slot/scheme/capability/chains binding is
    // answered only by signer-client; Host keeps only unlock/address checks.
    for removed in [
        "SignerKeySlot::EvmEcdsa",
        "SignerCapability::EvmEcdsa",
        "SignatureScheme::EvmEcdsa",
        "SignerKeySlot::SolanaEd25519",
        "SignerCapability::SolanaEd25519",
        "SignatureScheme::Ed25519",
        "identity.slot() != slot",
        "identity.scheme() != scheme",
        "identity.capability() != slot.capability()",
    ] {
        assert!(
            !write.contains(removed),
            "Host bridge write must not duplicate signer-client identity/slot mapping: {removed}"
        );
    }

    // The forwarding-only SignerClientPort wrapper is withdrawn; the signer
    // port is implemented directly on the signer client and execute/simulate
    // selection uses the explicit unavailable port without any socket contact.
    let bridge = files
        .iter()
        .find(|(name, _)| name == "host/bridge.rs")
        .map(|(_, text)| text)
        .expect("bridge host source present");
    assert!(!bridge.contains("SignerClientPort"));
    assert!(bridge.contains("impl BridgeSignerPort for SignerClient {"));
    assert!(bridge.contains("pub struct UnavailableSignerPort;"));
}
