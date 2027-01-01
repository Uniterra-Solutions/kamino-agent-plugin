//! F04 bridge CLI grammar, refusal matrix, endpoint policy and
//! `bridge-output/v1` text/JSON projection contract tests.

use std::collections::BTreeSet;

use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::{OutputMode, ProcessResult};
use uniclaviger_data::shapes::{SafeErrorCode, Timestamp, WalletAddress};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_terminal::{
    BridgeCommandInput, BridgeExecutionMode, BridgeParseOutcome, BridgeReportProjectionTask,
    BridgeSyntaxError, BridgeTransferLookup, ParsedBridgeCommand, RootHelpTopic, RootParseOutcome,
    bridge_help_text, bridge_report_exit_code, parse_bridge_argv, parse_root_argv,
};

const ETH_ADDR: &str = "0x1111111111111111111111111111111111111111";
const ETH_TOKEN: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const ETH_SPENDER: &str = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d";
const ETH_ZERO: &str = "0x0000000000000000000000000000000000000000";
const SOL_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const EVM_HASH: &str = "0x1212121212121212121212121212121212121212121212121212121212121212";
const DIGEST_LOWER: &str = "abababababababababababababababababababababababababababababababab";
const DIGEST_UPPER: &str = "ABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB";
const MESSAGE_ID: &str = "0303030303030303030303030303030303030303030303030303030303030303";
const DEFAULT_ETH_RPC: &str = "https://ethereum-rpc.publicnode.com";
const DEFAULT_ARB_RPC: &str = "https://arb1.arbitrum.io/rpc";
const DEFAULT_IRIS: &str = "https://iris-api.circle.com";
const TIME: i64 = 1_700_000_000_000;

fn parse_env(
    argv: &[&str],
    ethereum_env: Option<&str>,
    arbitrum_env: Option<&str>,
    iris_env: Option<&str>,
) -> BridgeParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    parse_bridge_argv(&owned, ethereum_env, arbitrum_env, iris_env, None)
}

fn parse_env_signer(
    argv: &[&str],
    ethereum_env: Option<&str>,
    arbitrum_env: Option<&str>,
    iris_env: Option<&str>,
    signer_env: Option<&str>,
) -> BridgeParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    parse_bridge_argv(&owned, ethereum_env, arbitrum_env, iris_env, signer_env)
}

fn parse(argv: &[&str]) -> BridgeParseOutcome {
    parse_env(argv, None, None, None)
}

fn parsed(outcome: BridgeParseOutcome) -> ParsedBridgeCommand {
    match outcome {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("expected parsed bridge command, got {other:?}"),
    }
}

fn syntax(outcome: BridgeParseOutcome) -> BridgeSyntaxError {
    match outcome {
        BridgeParseOutcome::Syntax(error) => {
            assert_eq!(error.exit_code(), 2);
            assert_eq!(error.message(), error.to_string());
            error
        }
        other => panic!("expected bridge syntax error, got {other:?}"),
    }
}

fn sol_signature() -> String {
    SignatureBytes::from_bytes([7u8; 64]).to_base58()
}

fn quote_argv() -> Vec<String> {
    vec![
        "quote".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--amount".into(),
        "100".into(),
    ]
}

fn prepare_argv() -> Vec<String> {
    vec![
        "prepare".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        ETH_ADDR.into(),
        "--recipient".into(),
        SOL_WALLET.into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
    ]
}

fn burn_argv() -> Vec<String> {
    let mut argv = prepare_argv();
    argv[0] = "burn".into();
    argv
}

fn approve_argv() -> Vec<String> {
    vec![
        "approve".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        ETH_ADDR.into(),
        "--token".into(),
        ETH_TOKEN.into(),
        "--spender".into(),
        ETH_SPENDER.into(),
        "--amount".into(),
        "100".into(),
    ]
}

fn receive_argv() -> Vec<String> {
    vec![
        "receive".into(),
        "--transfer-id".into(),
        "transfer-0001".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        SOL_WALLET.into(),
    ]
}

fn with_extra(base: &[String], extra: &[&str]) -> Vec<String> {
    let mut argv = base.to_vec();
    argv.extend(extra.iter().map(|value| value.to_string()));
    argv
}

fn parse_owned(argv: &[String]) -> BridgeParseOutcome {
    parse_bridge_argv(argv, None, None, None, None)
}

fn eth_to_sol() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta)
}

fn sol_to_arb() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne)
}

fn unknown_reason() -> UnknownReason {
    UnknownReason::new(UnknownReasonCode::NotApplicable, "not applicable here").unwrap()
}

fn quote_known(
    route: BridgeRoute,
    amount_units: u64,
    fee_bound_units: u64,
    mode: BridgeMode,
) -> BridgeQuote {
    let amount = UsdcAmount::new(amount_units).unwrap();
    let fee_bound = UsdcFee::new(fee_bound_units).unwrap();
    let source_currency = if route.source() == BridgeChain::SolanaMainnetBeta {
        NativeCurrency::Sol
    } else {
        NativeCurrency::Eth
    };
    let destination_currency = if route.destination() == BridgeChain::SolanaMainnetBeta {
        NativeCurrency::Sol
    } else {
        NativeCurrency::Eth
    };
    let approve_cost = if route.source() == BridgeChain::SolanaMainnetBeta {
        Fact::Unknown(
            UnknownReason::new(
                UnknownReasonCode::NotApplicable,
                "Solana source needs no approval",
            )
            .unwrap(),
        )
    } else {
        Fact::Known(NativeFee::new(route.source(), source_currency, 2_000).unwrap())
    };
    BridgeQuote::new(
        route,
        amount,
        mode,
        Fact::Known(UsdcFee::new(fee_bound_units).unwrap()),
        fee_bound,
        UsdcAmount::new(amount_units + fee_bound_units).unwrap(),
        UsdcAmount::new(amount_units - fee_bound_units).unwrap(),
        Fact::Known(NativeFee::new(route.source(), source_currency, 1_000).unwrap()),
        Fact::Known(NativeFee::new(route.destination(), destination_currency, 5_000).unwrap()),
        approve_cost,
        Fact::Known(SolanaRentEstimate::new(165, 2_039_280).unwrap()),
        Timestamp::from_millis(TIME),
    )
    .unwrap()
}

fn quote_unknown(
    route: BridgeRoute,
    amount_units: u64,
    fee_bound_units: u64,
    mode: BridgeMode,
) -> BridgeQuote {
    BridgeQuote::new(
        route,
        UsdcAmount::new(amount_units).unwrap(),
        mode,
        Fact::Unknown(unknown_reason()),
        UsdcFee::new(fee_bound_units).unwrap(),
        UsdcAmount::new(amount_units + fee_bound_units).unwrap(),
        UsdcAmount::new(amount_units - fee_bound_units).unwrap(),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Timestamp::from_millis(TIME),
    )
    .unwrap()
}

fn reasons(fields: &[&str]) -> Vec<BridgeFieldReason> {
    fields
        .iter()
        .map(|field| BridgeFieldReason::new(*field, "not present for this result").unwrap())
        .collect()
}

fn evm_tx(chain: BridgeChain) -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::evm(chain, EvmTransactionHash::parse(EVM_HASH).unwrap()).unwrap()
}

fn sol_tx() -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::solana(SignatureBytes::from_bytes([7u8; 64]))
}

fn message_id() -> MessageId {
    MessageId::parse_hex(MESSAGE_ID).unwrap()
}

fn digest() -> BridgeDigest {
    BridgeDigest::parse_hex(DIGEST_LOWER).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn build_report(
    command: BridgeCommand,
    step_result: BridgeStepResult,
    submitted: SubmittedState,
    transfer_status: BridgeTransferStatus,
    transfer_id: Option<&str>,
    route: Option<BridgeRoute>,
    mode: Option<BridgeMode>,
    amount: Option<UsdcAmount>,
    quote: Option<BridgeQuote>,
    source_tx: Option<BridgeTransactionIdentity>,
    destination_tx: Option<BridgeTransactionIdentity>,
    message_id: Option<MessageId>,
    attestation: Option<IrisAttestation>,
    confirmation_digest: Option<BridgeDigest>,
    expires_at: Option<Timestamp>,
    next_step: Option<BridgeNextStep>,
    error: Option<BridgeError>,
    warnings: Vec<String>,
) -> BridgeReport {
    let null_fields = [
        ("transferId", transfer_id.is_none()),
        ("route", route.is_none()),
        ("mode", mode.is_none()),
        ("amount", amount.is_none()),
        ("quote", quote.is_none()),
        ("sourceTx", source_tx.is_none()),
        ("destinationTx", destination_tx.is_none()),
        ("messageId", message_id.is_none()),
        ("attestation", attestation.is_none()),
        ("confirmationDigest", confirmation_digest.is_none()),
        ("expiresAt", expires_at.is_none()),
        ("nextStep", next_step.is_none()),
    ];
    let missing: Vec<&str> = null_fields
        .iter()
        .filter_map(|(field, missing)| missing.then_some(*field))
        .collect();
    BridgeReport::new(
        command,
        step_result,
        submitted,
        transfer_status,
        transfer_id.map(|id| BridgeTransferId::parse(id).unwrap()),
        route,
        mode,
        amount,
        quote,
        source_tx,
        destination_tx,
        message_id,
        attestation,
        confirmation_digest,
        expires_at,
        next_step,
        error,
        warnings,
        reasons(&missing),
        Timestamp::from_millis(TIME + 10),
    )
    .unwrap()
}

fn simulated_burn_report(quote: Option<BridgeQuote>) -> BridgeReport {
    let route = eth_to_sol();
    build_report(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        quote,
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        vec!["public RPC can see address and transaction intent".to_string()],
    )
}

fn golden_report() -> BridgeReport {
    let route = eth_to_sol();
    let attestation = IrisAttestation::new(
        message_id(),
        IrisAttestationStatus::Ready,
        Some(vec![1, 2, 3]),
        Timestamp::from_millis(TIME + 20_000),
        None,
    )
    .unwrap();
    build_report(
        BridgeCommand::Receive,
        BridgeStepResult::Confirmed,
        SubmittedState::True,
        BridgeTransferStatus::Completed,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote_known(route, 100_000_000, 0, BridgeMode::Standard)),
        Some(evm_tx(BridgeChain::EthereumMainnet)),
        Some(sol_tx()),
        Some(message_id()),
        Some(attestation),
        None,
        None,
        Some(BridgeNextStep::Complete),
        None,
        vec!["public RPC can see address and transaction intent".to_string()],
    )
}

fn pending_status_report() -> BridgeReport {
    let route = eth_to_sol();
    let pending = IrisAttestation::new(
        message_id(),
        IrisAttestationStatus::Pending,
        None,
        Timestamp::from_millis(TIME + 100),
        Some(
            UnknownReason::new(
                UnknownReasonCode::PendingAttestation,
                "Iris has not observed the proof yet",
            )
            .unwrap(),
        ),
    )
    .unwrap();
    build_report(
        BridgeCommand::Status,
        BridgeStepResult::Pending,
        SubmittedState::False,
        BridgeTransferStatus::AttestationPending,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        None,
        Some(evm_tx(BridgeChain::EthereumMainnet)),
        None,
        Some(message_id()),
        Some(pending),
        None,
        None,
        Some(BridgeNextStep::WaitForAttestation),
        None,
        Vec::new(),
    )
}

fn refused_report() -> BridgeReport {
    let route = eth_to_sol();
    build_report(
        BridgeCommand::Burn,
        BridgeStepResult::Refused,
        SubmittedState::False,
        BridgeTransferStatus::Rejected,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(BridgeNextStep::FixInput),
        Some(
            BridgeError::new(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Precheck,
                false,
                "Fix the bridge arguments and retry.",
            )
            .unwrap(),
        ),
        Vec::new(),
    )
}

fn submit_unknown_report() -> BridgeReport {
    let route = eth_to_sol();
    build_report(
        BridgeCommand::Burn,
        BridgeStepResult::Unknown,
        SubmittedState::Unknown,
        BridgeTransferStatus::SubmitUnknown,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote_known(route, 100_000_000, 0, BridgeMode::Standard)),
        Some(evm_tx(BridgeChain::EthereumMainnet)),
        None,
        None,
        None,
        None,
        None,
        Some(BridgeNextStep::CheckStatus),
        Some(
            BridgeError::new(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Submit,
                false,
                "Check the source transaction status before deciding.",
            )
            .unwrap(),
        ),
        Vec::new(),
    )
}

fn rendered(report: &BridgeReport, mode: OutputMode) -> String {
    match BridgeReportProjectionTask::run(report, mode) {
        ProcessResult::Completed(output) => output.content,
        other => panic!("expected completed bridge projection, got {other:?}"),
    }
}

fn assert_sensitive_scan_free(content: &str) {
    let lowered = content.to_ascii_lowercase();
    for marker in [
        "private key",
        "begin private",
        "begin openssh",
        "seed phrase",
        "passphrase",
        "keychain",
        "uniclaviger_signer_socket",
        "uniclaviger_rpc_url",
        "http://",
        "https://",
        "api-key=",
        "authorization:",
        ".sock",
    ] {
        assert!(
            !lowered.contains(marker),
            "output leaked sensitive marker {marker:?}: {content}"
        );
    }
}

// ---------------------------------------------------------------------------
// Grammar and mode contract
// ---------------------------------------------------------------------------

#[test]
fn all_nine_commands_parse_and_default_to_simulate() {
    let routes = parsed(parse(&["routes"]));
    assert_eq!(routes.command(), BridgeCommand::Routes);
    assert_eq!(
        routes.input(),
        &BridgeCommandInput::Routes {
            route: None,
            mode: None
        }
    );
    assert_eq!(routes.execution(), BridgeExecutionMode::Simulate);
    assert_eq!(routes.output_mode(), OutputMode::Text);

    let routes_filtered = parsed(parse(&[
        "routes",
        "--source",
        "arbitrum-one",
        "--destination",
        "solana-mainnet-beta",
        "--mode",
        "fast",
        "--json",
    ]));
    assert_eq!(
        routes_filtered.input(),
        &BridgeCommandInput::Routes {
            route: Some(BridgeRoute::new(
                BridgeChain::ArbitrumOne,
                BridgeChain::SolanaMainnetBeta
            )),
            mode: Some(BridgeMode::Fast),
        }
    );
    assert_eq!(routes_filtered.output_mode(), OutputMode::Json);

    let quote = parsed(parse(&[
        "quote",
        "--source",
        "solana-mainnet-beta",
        "--destination",
        "arbitrum-one",
        "--amount",
        "100.000001",
    ]));
    assert_eq!(quote.command(), BridgeCommand::Quote);
    assert_eq!(
        quote.input(),
        &BridgeCommandInput::Quote {
            route: sol_to_arb(),
            amount: UsdcAmount::new(100_000_001).unwrap(),
            mode: BridgeMode::Standard,
        }
    );

    let prepare = parsed(parse_owned(&prepare_argv()));
    match prepare.input() {
        BridgeCommandInput::Prepare {
            route,
            payer,
            recipient,
            amount,
            mode,
            fee_bound,
        } => {
            assert_eq!(*route, eth_to_sol());
            assert_eq!(
                payer,
                &ChainAccountAddress::evm(
                    BridgeChain::EthereumMainnet,
                    EvmAddress::parse(ETH_ADDR).unwrap()
                )
                .unwrap()
            );
            assert_eq!(
                recipient,
                &ChainAccountAddress::solana(WalletAddress::parse(SOL_WALLET).unwrap())
            );
            assert_eq!(*amount, UsdcAmount::new(100_000_000).unwrap());
            assert_eq!(*mode, BridgeMode::Standard);
            assert_eq!(*fee_bound, UsdcFee::new(500_000).unwrap());
        }
        other => panic!("expected prepare input, got {other:?}"),
    }
    assert_eq!(prepare.execution(), BridgeExecutionMode::Simulate);

    let approve = parsed(parse_owned(&approve_argv()));
    match approve.input() {
        BridgeCommandInput::Approve {
            route,
            payer,
            token,
            spender,
            allowance,
        } => {
            assert_eq!(*route, eth_to_sol());
            assert_eq!(payer.chain(), BridgeChain::EthereumMainnet);
            assert_eq!(token, &EvmAddress::parse(ETH_TOKEN).unwrap());
            assert_eq!(spender, &EvmAddress::parse(ETH_SPENDER).unwrap());
            assert_eq!(*allowance, UsdcAmount::new(100_000_000).unwrap());
        }
        other => panic!("expected approve input, got {other:?}"),
    }

    let burn = parsed(parse_owned(&burn_argv()));
    assert!(matches!(burn.input(), BridgeCommandInput::Burn { .. }));

    let status = parsed(parse(&[
        "status",
        "--transfer-id",
        "transfer-0001",
        "--message-id",
        MESSAGE_ID,
    ]));
    assert_eq!(status.command(), BridgeCommand::Status);
    assert_eq!(
        status.input(),
        &BridgeCommandInput::Status {
            lookup: BridgeTransferLookup::TransferId {
                transfer_id: BridgeTransferId::parse("transfer-0001").unwrap(),
            },
            message_id: Some(message_id()),
        }
    );

    let resume = parsed(parse(&["resume", "--transfer-id", "transfer-0001"]));
    assert_eq!(resume.command(), BridgeCommand::Resume);
    assert_eq!(
        resume.input(),
        &BridgeCommandInput::Resume {
            lookup: BridgeTransferLookup::TransferId {
                transfer_id: BridgeTransferId::parse("transfer-0001").unwrap(),
            },
            message_id: None,
        }
    );

    let reattest = parsed(parse(&["reattest", "--transfer-id", "transfer-0001"]));
    assert_eq!(reattest.command(), BridgeCommand::Reattest);
    assert_eq!(
        reattest.input(),
        &BridgeCommandInput::Reattest {
            lookup: BridgeTransferLookup::TransferId {
                transfer_id: BridgeTransferId::parse("transfer-0001").unwrap(),
            },
            message_id: None,
        }
    );

    let receive = parsed(parse_owned(&receive_argv()));
    assert_eq!(receive.command(), BridgeCommand::Receive);
    match receive.input() {
        BridgeCommandInput::Receive {
            transfer_id,
            destination,
            payer,
            message_id,
        } => {
            assert_eq!(transfer_id.as_str(), "transfer-0001");
            assert_eq!(*destination, BridgeChain::SolanaMainnetBeta);
            assert_eq!(payer.chain(), BridgeChain::SolanaMainnetBeta);
            assert_eq!(*message_id, None);
        }
        other => panic!("expected receive input, got {other:?}"),
    }
}

#[test]
fn status_lookup_accepts_source_transaction_forms_and_rejects_mixes() {
    let evm = parsed(parse(&[
        "status",
        "--source",
        "ethereum-mainnet",
        "--destination",
        "solana-mainnet-beta",
        "--tx-hash",
        EVM_HASH,
    ]));
    match evm.input() {
        BridgeCommandInput::Status { lookup, .. } => match lookup {
            BridgeTransferLookup::SourceTransaction {
                source,
                destination,
                transaction,
            } => {
                assert_eq!(*source, BridgeChain::EthereumMainnet);
                assert_eq!(*destination, Some(BridgeChain::SolanaMainnetBeta));
                assert_eq!(transaction, &evm_tx(BridgeChain::EthereumMainnet));
            }
            other => panic!("expected source transaction lookup, got {other:?}"),
        },
        other => panic!("expected status input, got {other:?}"),
    }

    let signature = sol_signature();
    let solana = parsed(parse(&[
        "status",
        "--source",
        "solana-mainnet-beta",
        "--tx-signature",
        &signature,
    ]));
    match solana.input() {
        BridgeCommandInput::Status { lookup, .. } => match lookup {
            BridgeTransferLookup::SourceTransaction {
                source,
                destination,
                transaction,
            } => {
                assert_eq!(*source, BridgeChain::SolanaMainnetBeta);
                assert_eq!(*destination, None);
                assert_eq!(transaction, &sol_tx());
            }
            other => panic!("expected source transaction lookup, got {other:?}"),
        },
        other => panic!("expected status input, got {other:?}"),
    }

    let zero_message_id = "00".repeat(32);
    for argv in [
        vec!["status"],
        vec!["status", "--source", "ethereum-mainnet"],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--tx-hash",
            EVM_HASH,
            "--tx-signature",
            signature.as_str(),
        ],
        vec![
            "status",
            "--source",
            "solana-mainnet-beta",
            "--tx-hash",
            EVM_HASH,
        ],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--tx-signature",
            signature.as_str(),
        ],
        vec![
            "status",
            "--transfer-id",
            "transfer-0001",
            "--source",
            "ethereum-mainnet",
        ],
        vec![
            "status",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
        ],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "arbitrum-one",
            "--tx-hash",
            EVM_HASH,
        ],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--tx-hash",
            "0x0000000000000000000000000000000000000000000000000000000000000000",
        ],
        vec![
            "status",
            "--source",
            "ethereum-mainnet",
            "--tx-hash",
            "0x1234",
        ],
        vec![
            "status",
            "--source",
            "solana-mainnet-beta",
            "--tx-signature",
            "not-base58",
        ],
        vec![
            "status",
            "--transfer-id",
            "transfer-0001",
            "--message-id",
            zero_message_id.as_str(),
        ],
    ] {
        let outcome = parse(&argv);
        assert_eq!(outcome.exit_code(), 2, "expected rejection for {argv:?}");
        let error = syntax(outcome);
        assert!(!error.message().is_empty());
        assert!(!error.message().contains(EVM_HASH));
        assert!(!error.message().contains(&signature));
    }
}

#[test]
fn mode_matrix_default_and_simulate_only_match_and_execute_requires_exact_pair() {
    for base in [approve_argv(), burn_argv(), receive_argv()] {
        let default = parsed(parse_owned(&base));
        let simulate = parsed(parse_owned(&with_extra(&base, &["--simulate-only"])));
        assert_eq!(default.execution(), BridgeExecutionMode::Simulate);
        assert_eq!(simulate.execution(), BridgeExecutionMode::Simulate);
        assert_eq!(default, simulate);

        let lower = parsed(parse_owned(&with_extra(
            &base,
            &["--execute", "--confirm-digest", DIGEST_LOWER],
        )));
        let upper = parsed(parse_owned(&with_extra(
            &base,
            &["--confirm-digest", DIGEST_UPPER, "--execute"],
        )));
        assert_eq!(lower.execution(), BridgeExecutionMode::Execute(digest()));
        assert_eq!(upper.execution(), BridgeExecutionMode::Execute(digest()));
        assert_eq!(lower.command(), upper.command());
    }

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
        let mut argv = approve_argv();
        argv.extend(extra.iter().cloned());
        let outcome = parse_owned(&argv);
        assert_eq!(
            outcome.exit_code(),
            2,
            "expected syntax rejection for {extra:?}"
        );
        let error = syntax(outcome);
        assert!(!error.message().contains("abab"));
        assert!(!error.message().contains("0x"));
        assert!(!error.message().is_empty());
    }

    // Read-only commands never accept execution, even with a valid digest pair.
    for base in [
        vec!["routes"],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "100",
        ],
        vec!["status", "--transfer-id", "transfer-0001"],
        vec!["resume", "--transfer-id", "transfer-0001"],
        vec!["reattest", "--transfer-id", "transfer-0001"],
    ] {
        let mut argv: Vec<String> = base.iter().map(|value| value.to_string()).collect();
        if argv[0] == "quote" {
            // quote with a valid pair must still reject --execute.
        }
        argv.extend([
            "--execute".into(),
            "--confirm-digest".into(),
            DIGEST_LOWER.into(),
        ]);
        let outcome = parse_owned(&argv);
        assert_eq!(
            outcome.exit_code(),
            2,
            "read-only command accepted execute: {argv:?}"
        );
        assert_eq!(
            syntax(outcome).message(),
            "unsupported option for this command"
        );
    }
}

#[test]
fn help_covers_commands_mode_privacy_rpc_disclosure_and_endpoint_policy() {
    for argv in [
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec!["routes", "--help"],
        vec!["quote", "-h"],
        vec!["prepare", "--help"],
        vec!["approve", "--help"],
        vec!["burn", "--help"],
        vec!["status", "--help"],
        vec!["resume", "--help"],
        vec!["reattest", "--help"],
        vec!["receive", "--help"],
    ] {
        let outcome = parse_env(&argv, Some("https://env.example/rpc"), None, None);
        assert_eq!(outcome, BridgeParseOutcome::Help);
        assert_eq!(outcome.exit_code(), 0);
    }
    let help = bridge_help_text();
    for required in [
        "routes",
        "quote",
        "prepare",
        "approve",
        "burn",
        "status",
        "resume",
        "reattest",
        "receive",
        "--simulate-only",
        "--execute --confirm-digest <64 hex>",
        "never signs or sends",
        "Public RPC endpoints see your public address and transaction intent",
        "https://ethereum-rpc.publicnode.com",
        "https://arb1.arbitrum.io/rpc",
        "https://iris-api.circle.com",
        "--ethereum-rpc-url",
        "UNICLAVIGER_ETHEREUM_RPC_URL",
        "--arbitrum-rpc-url",
        "UNICLAVIGER_ARBITRUM_RPC_URL",
        "--iris-url",
        "UNICLAVIGER_IRIS_URL",
        "Only the four bidirectional",
        "devnet, testnet, same-chain and EVM-to-EVM routes are rejected",
        "--yes",
        "stdin authorization and environment authorization are rejected",
        "There is no flag that skips simulation",
        "config file",
        "--rpc-url alias",
        "UNICLAVIGER_RPC_URL",
    ] {
        assert!(help.contains(required), "help missing {required}");
    }
    assert!(!help.to_ascii_lowercase().contains("private key material"));

    let outcome = parse(&[]);
    assert_eq!(outcome.exit_code(), 2);
    assert_eq!(syntax(outcome).message(), "missing command");
    let outcome = parse(&["help-extra"]);
    assert_eq!(outcome.exit_code(), 2);
    assert_eq!(syntax(outcome).exit_code(), 2);
}

// ---------------------------------------------------------------------------
// Refusal matrix
// ---------------------------------------------------------------------------

#[test]
fn route_matrix_rejects_unapproved_evm_evm_same_chain_and_unknown_networks() {
    let accepted = [
        ("ethereum-mainnet", "solana-mainnet-beta"),
        ("solana-mainnet-beta", "ethereum-mainnet"),
        ("arbitrum-one", "solana-mainnet-beta"),
        ("solana-mainnet-beta", "arbitrum-one"),
    ];
    for (source, destination) in accepted {
        let outcome = parse(&[
            "quote",
            "--source",
            source,
            "--destination",
            destination,
            "--amount",
            "1",
        ]);
        let command = parsed(outcome);
        match command.input() {
            BridgeCommandInput::Quote { route, .. } => {
                assert_eq!(route.source().as_str(), source);
                assert_eq!(route.destination().as_str(), destination);
            }
            other => panic!("expected quote, got {other:?}"),
        }
    }

    let rejected = [
        ("ethereum-mainnet", "arbitrum-one"),
        ("arbitrum-one", "ethereum-mainnet"),
        ("ethereum-mainnet", "ethereum-mainnet"),
        ("arbitrum-one", "arbitrum-one"),
        ("solana-mainnet-beta", "solana-mainnet-beta"),
        ("ethereum-mainnet", "devnet"),
        ("devnet", "ethereum-mainnet"),
        ("ethereum-mainnet", "testnet"),
        ("ethereum-mainnet", "mainnet-beta"),
        ("ethereum-mainnet", "unknown-network"),
    ];
    for (source, destination) in rejected {
        let argv = [
            "quote",
            "--source",
            source,
            "--destination",
            destination,
            "--amount",
            "1",
        ];
        let outcome = parse(&argv);
        assert_eq!(
            outcome.exit_code(),
            2,
            "expected route rejection for {source}->{destination}"
        );
        let error = syntax(outcome);
        assert!(!error.message().contains(source));
        assert!(!error.message().contains(destination));
    }

    // routes accepts either both chains or neither, and rejects bad pairs.
    for argv in [
        vec!["routes", "--source", "ethereum-mainnet"],
        vec!["routes", "--destination", "solana-mainnet-beta"],
        vec![
            "routes",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "arbitrum-one",
        ],
        vec![
            "routes",
            "--source",
            "solana-mainnet-beta",
            "--destination",
            "solana-mainnet-beta",
        ],
    ] {
        let outcome = parse(&argv);
        assert_eq!(
            outcome.exit_code(),
            2,
            "expected routes rejection for {argv:?}"
        );
    }
}

#[test]
fn command_matrix_rejects_missing_wrong_and_incompatible_options() {
    let rejected: Vec<Vec<String>> = vec![
        // Missing required fields.
        vec!["quote".into()],
        vec!["quote".into(), "--source".into(), "ethereum-mainnet".into()],
        vec![
            "quote".into(),
            "--source".into(),
            "ethereum-mainnet".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
        ],
        vec!["prepare".into()],
        vec![
            "prepare".into(),
            "--source".into(),
            "ethereum-mainnet".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
        ],
        vec!["approve".into()],
        vec![
            "approve".into(),
            "--source".into(),
            "ethereum-mainnet".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
        ],
        vec!["burn".into()],
        vec!["receive".into()],
        vec![
            "receive".into(),
            "--transfer-id".into(),
            "transfer-0001".into(),
        ],
        vec![
            "receive".into(),
            "--transfer-id".into(),
            "transfer-0001".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
        ],
        // Solana source cannot approve.
        vec![
            "approve".into(),
            "--source".into(),
            "solana-mainnet-beta".into(),
            "--destination".into(),
            "ethereum-mainnet".into(),
            "--payer".into(),
            SOL_WALLET.into(),
            "--token".into(),
            ETH_TOKEN.into(),
            "--spender".into(),
            ETH_SPENDER.into(),
            "--amount".into(),
            "1".into(),
        ],
        // Options that belong to another command.
        vec!["routes".into(), "--amount".into(), "1".into()],
        with_extra(&quote_argv(), &["--fee-bound", "0.1"]),
        with_extra(&quote_argv(), &["--payer", ETH_ADDR]),
        with_extra(&prepare_argv(), &["--transfer-id", "transfer-0001"]),
        with_extra(&approve_argv(), &["--recipient", SOL_WALLET]),
        with_extra(&approve_argv(), &["--mode", "fast"]),
        with_extra(&approve_argv(), &["--fee-bound", "0"]),
        with_extra(&burn_argv(), &["--token", ETH_TOKEN]),
        with_extra(&burn_argv(), &["--spender", ETH_SPENDER]),
        with_extra(&receive_argv(), &["--source", "ethereum-mainnet"]),
        with_extra(&receive_argv(), &["--tx-hash", EVM_HASH]),
        with_extra(
            &[
                "status".into(),
                "--transfer-id".into(),
                "transfer-0001".into(),
            ],
            &["--amount", "1"],
        ),
        // Confirmation/authorization shortcuts and unknown flags.
        with_extra(&burn_argv(), &["--yes"]),
        with_extra(&burn_argv(), &["-y"]),
        with_extra(&burn_argv(), &["--confirm"]),
        with_extra(&burn_argv(), &["--skip-simulate"]),
        with_extra(&burn_argv(), &["--no-simulate"]),
        with_extra(&burn_argv(), &["--skip-preflight"]),
        with_extra(&burn_argv(), &["--force"]),
        with_extra(&burn_argv(), &["--send"]),
        with_extra(&burn_argv(), &["--stdin"]),
        with_extra(&burn_argv(), &["--from-stdin"]),
        with_extra(&burn_argv(), &["--confirm-from-stdin"]),
        with_extra(&burn_argv(), &["--env-confirm"]),
        with_extra(&burn_argv(), &["--confirm-from-env"]),
        with_extra(&burn_argv(), &["--rpc-url", "https://solana.example/rpc"]),
        with_extra(
            &burn_argv(),
            &["--solana-rpc-url", "https://solana.example/rpc"],
        ),
        with_extra(&burn_argv(), &["--config", "default"]),
        with_extra(&burn_argv(), &["--network", "mainnet-beta"]),
        with_extra(&burn_argv(), &["--network", "devnet"]),
        with_extra(&burn_argv(), &["--bogus"]),
        vec!["burn".into(), "--liquidity-base-units".into(), "1".into()],
        vec!["deposit-collateral".into()],
        vec!["positions".into()],
        vec!["transfer".into()],
        vec!["burn".into(), "extra".into()],
        vec!["--version".into()],
        vec!["version".into()],
        // Missing option values.
        vec!["quote".into(), "--source".into()],
        vec![
            "quote".into(),
            "--source".into(),
            "ethereum-mainnet".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
            "--amount".into(),
        ],
        vec![
            "burn".into(),
            "--source".into(),
            "ethereum-mainnet".into(),
            "--destination".into(),
            "solana-mainnet-beta".into(),
            "--payer".into(),
            ETH_ADDR.into(),
            "--recipient".into(),
            SOL_WALLET.into(),
            "--amount".into(),
            "1".into(),
            "--fee-bound".into(),
        ],
        // Duplicate options.
        with_extra(&burn_argv(), &["--source", "ethereum-mainnet"]),
        with_extra(&burn_argv(), &["--destination", "solana-mainnet-beta"]),
        with_extra(&burn_argv(), &["--payer", ETH_ADDR]),
        with_extra(&burn_argv(), &["--recipient", SOL_WALLET]),
        with_extra(&burn_argv(), &["--amount", "2"]),
        with_extra(&burn_argv(), &["--fee-bound", "0.1"]),
        with_extra(&burn_argv(), &["--mode", "fast", "--mode", "standard"]),
        with_extra(&burn_argv(), &["--json", "--json"]),
        with_extra(
            &burn_argv(),
            &[
                "--ethereum-rpc-url",
                "https://a.example",
                "--ethereum-rpc-url",
                "https://b.example",
            ],
        ),
        with_extra(
            &burn_argv(),
            &[
                "--arbitrum-rpc-url",
                "https://a.example",
                "--arbitrum-rpc-url",
                "https://b.example",
            ],
        ),
        with_extra(
            &burn_argv(),
            &[
                "--iris-url",
                "https://a.example",
                "--iris-url",
                "https://b.example",
            ],
        ),
        with_extra(
            &burn_argv(),
            &[
                "--execute",
                "--confirm-digest",
                DIGEST_LOWER,
                "--confirm-digest",
                DIGEST_LOWER,
            ],
        ),
        with_extra(&burn_argv(), &["--signer-socket"]),
        with_extra(&burn_argv(), &["--signer-socket", "relative.sock"]),
        with_extra(
            &burn_argv(),
            &[
                "--signer-socket",
                "/tmp/first.sock",
                "--signer-socket",
                "/tmp/second.sock",
            ],
        ),
    ];
    for argv in rejected {
        let outcome = parse_owned(&argv);
        assert_eq!(outcome.exit_code(), 2, "expected rejection for {argv:?}");
        let error = syntax(outcome);
        assert!(!error.message().is_empty());
        assert!(!error.message().contains(ETH_ADDR));
        assert!(!error.message().contains(SOL_WALLET));
        assert!(!error.message().contains(EVM_HASH));
        assert!(!error.message().contains("a.example"));
    }
    let simulate_signer = parse_env_signer(
        &[
            "receive",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            SOL_WALLET,
            "--signer-socket",
            "/tmp/socket",
        ],
        None,
        None,
        None,
        Some("relative-ignored-in-simulate.sock"),
    );
    assert_eq!(parsed(simulate_signer).signer_socket(), None);
    let execute_signer = parse_env_signer(
        &[
            "receive",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            SOL_WALLET,
            "--execute",
            "--confirm-digest",
            DIGEST_LOWER,
            "--signer-socket",
            "/tmp/socket",
        ],
        None,
        None,
        None,
        Some("relative-ignored-because-flag-wins.sock"),
    );
    assert_eq!(
        parsed(execute_signer).signer_socket().unwrap().as_str(),
        "/tmp/socket"
    );
    let execute_env = parse_env_signer(
        &[
            "receive",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            SOL_WALLET,
            "--execute",
            "--confirm-digest",
            DIGEST_LOWER,
        ],
        None,
        None,
        None,
        Some("  /tmp/env.sock  "),
    );
    assert_eq!(
        parsed(execute_env).signer_socket().unwrap().as_str(),
        "/tmp/env.sock"
    );
    let invalid_env = parse_env_signer(
        &[
            "receive",
            "--transfer-id",
            "transfer-0001",
            "--destination",
            "solana-mainnet-beta",
            "--payer",
            SOL_WALLET,
            "--execute",
            "--confirm-digest",
            DIGEST_LOWER,
        ],
        None,
        None,
        None,
        Some("relative-env.sock"),
    );
    assert_eq!(syntax(invalid_env).message(), "invalid signer socket path");
}

#[test]
fn amount_fee_bound_and_address_matrix_rejects_invalid_values_without_echo() {
    for text in ["1", "0.000001", "100", "10000000"] {
        let argv = [
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            text,
        ];
        let command = parsed(parse(&argv));
        match command.input() {
            BridgeCommandInput::Quote { amount, .. } => {
                assert_eq!(amount.to_decimal_string().parse::<f64>().is_ok(), true);
            }
            other => panic!("expected quote, got {other:?}"),
        }
    }
    let rejected_amounts = [
        "0",
        "00",
        "01",
        "-1",
        "+1",
        "1.0000000",
        "1e3",
        "0x10",
        "",
        " 1",
        "1 ",
        "10000000.000001",
        "10000001",
        "999999999999999999999",
        "١",
        "abc",
        "1_000",
    ];
    for text in rejected_amounts {
        for (flag, base) in [("--amount", quote_argv()), ("--fee-bound", prepare_argv())] {
            if flag == "--fee-bound" && text == "0" {
                continue;
            }
            let mut argv = base;
            let position = argv.iter().position(|arg| arg == flag).unwrap() + 1;
            argv[position] = text.to_string();
            let outcome = parse_owned(&argv);
            assert_eq!(outcome.exit_code(), 2, "{flag} {text:?}");
            let error = syntax(outcome);
            if !text.is_empty() && text.trim() == text {
                assert!(!error.message().contains(text), "error echoed {text:?}");
            }
        }
    }
    // Zero is a valid fee bound while the transfer amount stays positive.
    {
        let mut argv = prepare_argv();
        let position = argv.iter().position(|arg| arg == "--fee-bound").unwrap() + 1;
        argv[position] = "0".to_string();
        let command = parsed(parse_owned(&argv));
        match command.input() {
            BridgeCommandInput::Prepare { fee_bound, .. } => {
                assert_eq!(*fee_bound, UsdcFee::ZERO);
            }
            other => panic!("expected prepare input, got {other:?}"),
        }
    }
    // Fee bound must be strictly less than amount.
    for bound in ["100", "100.000001"] {
        let mut argv = prepare_argv();
        let position = argv.iter().position(|arg| arg == "--fee-bound").unwrap() + 1;
        argv[position] = bound.to_string();
        let outcome = parse_owned(&argv);
        assert_eq!(outcome.exit_code(), 2, "fee bound {bound}");
        assert_eq!(
            syntax(outcome).message(),
            "fee bound must be less than the transfer amount"
        );
    }

    // Address family and EVM zero address checks.
    let invalid_evm_payer = [
        ETH_ZERO,
        "not-an-address",
        "0x1234",
        SOL_WALLET,
        "0x111111111111111111111111111111111111111g",
        "SECRETADDRESSDONOTLEAK",
    ];
    for value in invalid_evm_payer {
        let mut argv = burn_argv();
        let position = argv.iter().position(|arg| arg == "--payer").unwrap() + 1;
        argv[position] = value.to_string();
        let outcome = parse_owned(&argv);
        assert_eq!(outcome.exit_code(), 2, "payer {value:?}");
        let error = syntax(outcome);
        assert!(!error.message().contains(value));
        assert!(!error.message().contains("SECRET"));
    }
    for value in [
        ETH_ADDR,
        "not-solana",
        "SECRETKEYDONOTLEAK",
        "0x1111111111111111111111111111111111111111",
    ] {
        let mut argv = burn_argv();
        let position = argv.iter().position(|arg| arg == "--recipient").unwrap() + 1;
        argv[position] = value.to_string();
        let outcome = parse_owned(&argv);
        assert_eq!(outcome.exit_code(), 2, "recipient {value:?}");
        assert!(!syntax(outcome).message().contains(value));
    }
    for invalid_value in [ETH_ZERO, "bad", SOL_WALLET] {
        for flag in ["--token", "--spender"] {
            let mut argv = approve_argv();
            let position = argv.iter().position(|arg| arg == flag).unwrap() + 1;
            argv[position] = invalid_value.to_string();
            let outcome = parse_owned(&argv);
            assert_eq!(outcome.exit_code(), 2, "{flag} {invalid_value:?}");
            assert!(!syntax(outcome).message().contains(invalid_value));
        }
    }
    for invalid_value in [
        "",
        "bad transfer id",
        "transfer with space",
        "bad/transfer",
        "-",
        "_",
    ] {
        let outcome = parse(&["status", "--transfer-id", invalid_value]);
        assert_eq!(outcome.exit_code(), 2, "transfer id {invalid_value:?}");
        if !invalid_value.is_empty() {
            assert!(!syntax(outcome).message().contains(invalid_value));
        }
    }
    for invalid_value in ["00".repeat(32).as_str(), "bad", "1234"] {
        let outcome = parse(&[
            "status",
            "--transfer-id",
            "transfer-0001",
            "--message-id",
            invalid_value,
        ]);
        assert_eq!(outcome.exit_code(), 2, "message id {invalid_value:?}");
    }
}

// ---------------------------------------------------------------------------
// Endpoint policy
// ---------------------------------------------------------------------------

#[test]
fn endpoint_defaults_and_priority_follow_exact_network_specific_layers() {
    let defaults = parsed(parse(&["routes"]));
    assert_eq!(defaults.ethereum_rpc_url(), DEFAULT_ETH_RPC);
    assert_eq!(defaults.arbitrum_rpc_url(), DEFAULT_ARB_RPC);
    assert_eq!(defaults.iris_url(), DEFAULT_IRIS);
    assert_eq!(
        defaults.ethereum_rpc_url(),
        "https://ethereum-rpc.publicnode.com"
    );
    assert_eq!(defaults.arbitrum_rpc_url(), "https://arb1.arbitrum.io/rpc");
    assert_eq!(defaults.iris_url(), "https://iris-api.circle.com");

    let flag_wins = parsed(parse_env(
        &[
            "routes",
            "--ethereum-rpc-url",
            "  https://eth-flag.example/rpc  ",
            "--arbitrum-rpc-url",
            "  https://arb-flag.example/rpc  ",
            "--iris-url",
            "  https://iris-flag.example/base  ",
        ],
        Some("https://eth-env.example/rpc"),
        Some("https://arb-env.example/rpc"),
        Some("https://iris-env.example/base"),
    ));
    assert_eq!(flag_wins.ethereum_rpc_url(), "https://eth-flag.example/rpc");
    assert_eq!(flag_wins.arbitrum_rpc_url(), "https://arb-flag.example/rpc");
    assert_eq!(flag_wins.iris_url(), "https://iris-flag.example/base");

    let blank_flag_uses_env = parsed(parse_env(
        &[
            "routes",
            "--ethereum-rpc-url",
            " \t ",
            "--arbitrum-rpc-url",
            "",
            "--iris-url",
            "  ",
        ],
        Some("  https://eth-env.example/rpc  "),
        Some("  https://arb-env.example/rpc  "),
        Some("  https://iris-env.example/base  "),
    ));
    assert_eq!(
        blank_flag_uses_env.ethereum_rpc_url(),
        "https://eth-env.example/rpc"
    );
    assert_eq!(
        blank_flag_uses_env.arbitrum_rpc_url(),
        "https://arb-env.example/rpc"
    );
    assert_eq!(
        blank_flag_uses_env.iris_url(),
        "https://iris-env.example/base"
    );

    for env in [None, Some(""), Some("   \n\t")] {
        let default = parsed(parse_env(&["routes"], env, env, env));
        assert_eq!(default.ethereum_rpc_url(), DEFAULT_ETH_RPC);
        assert_eq!(default.arbitrum_rpc_url(), DEFAULT_ARB_RPC);
        assert_eq!(default.iris_url(), DEFAULT_IRIS);
    }

    // Blank flag plus blank env falls through to the public default.
    let blank_both = parsed(parse_env(
        &[
            "routes",
            "--ethereum-rpc-url",
            "   ",
            "--arbitrum-rpc-url",
            "   ",
            "--iris-url",
            "   ",
        ],
        Some("   "),
        Some("   "),
        Some("   "),
    ));
    assert_eq!(blank_both.ethereum_rpc_url(), DEFAULT_ETH_RPC);
    assert_eq!(blank_both.arbitrum_rpc_url(), DEFAULT_ARB_RPC);
    assert_eq!(blank_both.iris_url(), DEFAULT_IRIS);

    // Valid URL forms are preserved for transport.
    for valid in [
        "http://localhost:8899",
        "https://rpc.example.com/path?x=1",
        "https://[::1]:8899/rpc",
        "https://host",
        "https://host:65535",
        "HTTPS://Host.Example/rpc",
    ] {
        let command = parsed(parse(&["routes", "--ethereum-rpc-url", valid]));
        assert_eq!(command.ethereum_rpc_url(), valid);
    }
}

#[test]
fn first_nonblank_invalid_endpoint_rejects_without_fallback_or_echo() {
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
        // Invalid non-blank flag never falls back to a valid env or default.
        for (flag, error_message) in [
            ("--ethereum-rpc-url", "invalid Ethereum RPC URL"),
            ("--arbitrum-rpc-url", "invalid Arbitrum RPC URL"),
            ("--iris-url", "invalid Iris URL"),
        ] {
            let outcome = parse_env(
                &["routes", flag, url],
                Some("https://eth-env.example/rpc"),
                Some("https://arb-env.example/rpc"),
                Some("https://iris-env.example/base"),
            );
            let error = syntax(outcome);
            assert_eq!(error.message(), error_message, "{flag} {url}");
            assert!(!error.message().contains(url));
            assert!(!error.message().contains("env.example"));
        }
    }
    // Invalid non-blank env never falls back to the default.
    for (eth_env, arb_env, iris_env, expected) in [
        (Some("not-a-url"), None, None, "invalid Ethereum RPC URL"),
        (None, Some("not-a-url"), None, "invalid Arbitrum RPC URL"),
        (None, None, Some("not-a-url"), "invalid Iris URL"),
    ] {
        let outcome = parse_env(&["routes"], eth_env, arb_env, iris_env);
        let error = syntax(outcome);
        assert_eq!(error.message(), expected);
        assert!(!error.message().contains("not-a-url"));
    }

    // Each endpoint is independent; an invalid env for one network is not
    // replaced by another network's valid flag or env.
    let cross = parse_env(
        &[
            "routes",
            "--arbitrum-rpc-url",
            "https://arb-flag.example/rpc",
        ],
        Some("not-a-url"),
        Some("https://arb-env.example/rpc"),
        None,
    );
    assert_eq!(syntax(cross).message(), "invalid Ethereum RPC URL");

    // The generic Solana alias, config keys and network flag are not accepted.
    for argv in [
        vec!["routes", "--rpc-url", "https://solana.example/rpc"],
        vec!["routes", "--config", "default"],
        vec!["routes", "--network", "mainnet-beta"],
        vec!["routes", "--solana-rpc-url", "https://solana.example/rpc"],
    ] {
        let outcome = parse_env(&argv, None, None, None);
        assert_eq!(outcome.exit_code(), 2, "expected reject for {argv:?}");
    }

    // Credentials in a valid URL's query stay for transport but are never
    // printed by debug; an invalid credential URL is not echoed either.
    let credential_url = "https://rpc.example/path?api-key=topsecret";
    let with_secret = parsed(parse(&["routes", "--ethereum-rpc-url", credential_url]));
    assert_eq!(with_secret.ethereum_rpc_url(), credential_url);
    let debug = format!("{with_secret:?}");
    assert!(!debug.contains("topsecret"));
    assert!(!debug.contains("rpc.example"));
    assert!(!debug.contains(DEFAULT_ETH_RPC));
    assert!(!debug.contains(DEFAULT_ARB_RPC));
    assert!(!debug.contains(DEFAULT_IRIS));
    assert_eq!(debug.matches("<redacted>").count(), 3);

    let invalid_credential = parse_env(
        &[
            "routes",
            "--ethereum-rpc-url",
            "https://user:topsecret@rpc.example/path",
        ],
        None,
        None,
        None,
    );
    let error = syntax(invalid_credential);
    assert!(!error.message().contains("topsecret"));
    assert!(!error.message().contains("rpc.example"));
    assert!(!format!("{error:?}").contains("topsecret"));
}

// ---------------------------------------------------------------------------
// bridge-output/v1 projection, schema, fixture and exit codes
// ---------------------------------------------------------------------------

fn bridge_schema() -> Value {
    let path = format!(
        "{}/../../../contracts/bridge/bridge-output-v1.schema.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_str(&text).unwrap()
}

fn bridge_fixture() -> Value {
    let path = format!(
        "{}/../../../fixtures/transactions/bridge-output.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_str(&text).unwrap()
}

fn validate_type(value: &Value, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        _ => false,
    }
}

fn validate_against_schema(value: &Value, schema: &Value, root: &Value) -> Result<(), String> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let name = reference
            .strip_prefix("#/$defs/")
            .ok_or_else(|| format!("unsupported schema ref: {reference}"))?;
        let target = root
            .get("$defs")
            .and_then(|defs| defs.get(name))
            .ok_or_else(|| format!("missing schema definition: {name}"))?;
        return validate_against_schema(value, target, root);
    }
    if let Some(options) = schema.get("allOf").and_then(Value::as_array) {
        for option in options {
            validate_against_schema(value, option, root)?;
        }
    }
    if let Some(condition) = schema.get("if") {
        if validate_against_schema(value, condition, root).is_ok() {
            if let Some(then_schema) = schema.get("then") {
                validate_against_schema(value, then_schema, root)?;
            }
        } else if let Some(else_schema) = schema.get("else") {
            validate_against_schema(value, else_schema, root)?;
        }
    }
    if let Some(inner) = schema.get("not") {
        if validate_against_schema(value, inner, root).is_ok() {
            return Err("not branch matched".to_string());
        }
    }
    if let Some(options) = schema.get("oneOf").and_then(Value::as_array) {
        let matches = options
            .iter()
            .filter(|option| validate_against_schema(value, option, root).is_ok())
            .count();
        if matches != 1 {
            return Err(format!("oneOf matched {matches} branches"));
        }
    }
    if let Some(options) = schema.get("anyOf").and_then(Value::as_array) {
        if !options
            .iter()
            .any(|option| validate_against_schema(value, option, root).is_ok())
        {
            return Err("anyOf matched no branch".to_string());
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return Err(format!("const mismatch: expected {expected}, got {value}"));
        }
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        if !options.contains(value) {
            return Err(format!("enum mismatch: {value}"));
        }
    }
    if let Some(types) = schema.get("type") {
        let matches = match types {
            Value::String(name) => validate_type(value, name),
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| validate_type(value, name)),
            _ => false,
        };
        if !matches {
            return Err(format!("type mismatch: expected {types}, got {value}"));
        }
    }
    if let Some(min) = schema.get("minimum").and_then(Value::as_u64) {
        if value.as_u64().is_some_and(|actual| actual < min) {
            return Err(format!("value below minimum {min}"));
        }
    }
    if let Some(min) = schema.get("minLength").and_then(Value::as_u64) {
        if value.as_str().is_some_and(|text| (text.len() as u64) < min) {
            return Err(format!("string shorter than minLength {min}"));
        }
    }
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        let object = value
            .as_object()
            .ok_or_else(|| "required applies to non-object".to_string())?;
        for key in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(key) {
                return Err(format!("missing required field: {key}"));
            }
        }
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        if let Some(object) = value.as_object() {
            for (key, subschema) in properties {
                if let Some(inner) = object.get(key) {
                    validate_against_schema(inner, subschema, root)
                        .map_err(|error| format!("{key}: {error}"))?;
                }
            }
            if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
                for key in object.keys() {
                    if !properties.contains_key(key) {
                        return Err(format!("unexpected additional property: {key}"));
                    }
                }
            }
        }
    }
    if let Some(items) = schema.get("items") {
        if let Some(array) = value.as_array() {
            for (index, item) in array.iter().enumerate() {
                validate_against_schema(item, items, root)
                    .map_err(|error| format!("[{index}]: {error}"))?;
            }
        }
    }
    if let Some(array) = value.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64) {
            if (array.len() as u64) < min {
                return Err(format!("array shorter than minItems {min}"));
            }
        }
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64) {
            if (array.len() as u64) > max {
                return Err(format!("array longer than maxItems {max}"));
            }
        }
        if let Some(contains) = schema.get("contains") {
            let min = schema
                .get("minContains")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let matches = array
                .iter()
                .filter(|item| validate_against_schema(item, contains, root).is_ok())
                .count() as u64;
            if matches < min {
                return Err(format!("contains matched {matches} < {min}"));
            }
        }
    }
    Ok(())
}

#[test]
fn bridge_output_matches_fixture_schema_and_text_projection() {
    let schema = bridge_schema();
    let fixture = bridge_fixture();
    validate_against_schema(&fixture, &schema, &schema).unwrap();
    assert_eq!(fixture["schemaVersion"], "bridge-output/v1");
    assert_ne!(fixture["schemaVersion"], "tx-output/v2");

    let report = golden_report();
    let json = rendered(&report, OutputMode::Json);
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value, fixture);
    validate_against_schema(&value, &schema, &schema).unwrap();
    assert_eq!(value["command"], "receive");
    assert_eq!(value["stepResult"], "confirmed");
    assert_eq!(value["transferStatus"], "completed");
    assert_eq!(value["submitted"], "true");
    assert_eq!(value["amount"], "100.000000");
    assert_eq!(value["route"]["source"], "ethereum-mainnet");
    assert_eq!(value["route"]["destination"], "solana-mainnet-beta");
    assert_eq!(value["sourceTx"]["chain"], "ethereum-mainnet");
    assert_eq!(value["destinationTx"]["chain"], "solana-mainnet-beta");
    assert!(value["sourceTx"]["kind"].is_object());
    assert!(value["destinationTx"]["kind"].is_object());
    assert_eq!(value["messageId"], MESSAGE_ID);
    assert_eq!(value["attestation"]["status"], "ready");
    assert_eq!(value["nextStep"], "complete");
    assert_eq!(value["quote"]["amount"], "100.000000");
    assert_eq!(value["quote"]["mode"], "standard");
    assert_eq!(value["quote"]["feeBound"], "0.000000");
    assert!(value["quote"]["protocolFee"].is_object());
    assert_eq!(
        value["quote"]["sourceNativeFee"]["value"]["baseUnits"],
        "1000"
    );
    assert!(value["quote"]["sourceNativeFee"]["value"]["baseUnits"].is_string());
    assert_eq!(value["quote"]["solanaRent"]["value"]["lamports"], "2039280");
    assert!(value["quote"]["solanaRent"]["value"]["lamports"].is_string());
    assert_eq!(value["quote"]["solanaRent"]["value"]["accountBytes"], 165);
    assert_eq!(value["confirmationDigest"], Value::Null);
    assert_eq!(value["expiresAt"], Value::Null);
    let missing_fields: BTreeSet<&str> = value["missingReasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        missing_fields,
        BTreeSet::from(["confirmationDigest", "expiresAt"])
    );
    assert_eq!(bridge_report_exit_code(&report), 0);
    assert_sensitive_scan_free(&json);

    let text = rendered(&report, OutputMode::Text);
    for required in [
        "Schema version: bridge-output/v1",
        "Command: receive",
        "Step result: confirmed",
        "Submitted: true",
        "Transfer status: completed",
        "Transfer id: transfer-0001",
        "Route: ethereum-mainnet->solana-mainnet-beta",
        "Mode: standard",
        "Amount: 100.000000",
        "Source tx: ethereum-mainnet evm_hash 0x",
        "Destination tx: solana-mainnet-beta solana_signature ",
        "Message id: ",
        "Attestation: messageId=",
        "status=ready",
        "Next step: complete",
        "Error: null",
        "Warnings: public RPC can see address and transaction intent",
        "Confirmation digest: null (not present for this result)",
        "Expires at: null (not present for this result)",
        "Observed at: 2023-11-14T22:13:20.010Z",
    ] {
        assert!(text.contains(required), "text missing {required}:\n{text}");
    }
    assert_sensitive_scan_free(&text);

    // Other report classes also satisfy the same schema.
    for report in [
        simulated_burn_report(Some(quote_known(
            eth_to_sol(),
            100_000_000,
            0,
            BridgeMode::Standard,
        ))),
        pending_status_report(),
        refused_report(),
        submit_unknown_report(),
    ] {
        let json = rendered(&report, OutputMode::Json);
        let value: Value = serde_json::from_str(&json).unwrap();
        validate_against_schema(&value, &schema, &schema)
            .unwrap_or_else(|error| panic!("schema failure for {value}: {error}"));
    }
}

#[test]
fn simulated_and_pending_outputs_keep_null_reasons_unknowns_and_exact_strings() {
    let route = eth_to_sol();
    let unknown_quote = quote_unknown(route, 100_000_001, 1_000_000, BridgeMode::Fast);
    let simulated = build_report(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some("transfer-0001"),
        Some(route),
        Some(BridgeMode::Fast),
        Some(UsdcAmount::new(100_000_001).unwrap()),
        Some(unknown_quote),
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        vec!["public RPC can see address and transaction intent".to_string()],
    );
    let json = rendered(&simulated, OutputMode::Json);
    let value: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "bridge-output/v1");
    assert_eq!(value["command"], "burn");
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["transferStatus"], "burn_simulated");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["amount"], "100.000001");
    assert_eq!(value["quote"]["mode"], "fast");
    assert_eq!(value["quote"]["protocolFee"]["kind"], "unknown");
    assert_eq!(value["quote"]["amount"], "100.000001");
    assert_eq!(value["quote"]["maxDebit"], "101.000001");
    assert_eq!(value["quote"]["minReceived"], "99.000001");
    assert_eq!(value["confirmationDigest"], DIGEST_LOWER);
    assert_eq!(value["expiresAt"], TIME + 300_000);
    assert!(value["sourceTx"].is_null());
    assert!(value["destinationTx"].is_null());
    assert!(value["messageId"].is_null());
    assert!(value["attestation"].is_null());
    let missing: BTreeSet<String> = value["missingReasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["field"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        missing,
        BTreeSet::from([
            "sourceTx".to_string(),
            "destinationTx".to_string(),
            "messageId".to_string(),
            "attestation".to_string(),
        ])
    );
    assert_sensitive_scan_free(&json);
    let text = rendered(&simulated, OutputMode::Text);
    for required in [
        "Step result: simulated",
        "Submitted: false",
        "Transfer status: burn_simulated",
        "Source tx: null (not present for this result)",
        "Destination tx: null (not present for this result)",
        "Message id: null (not present for this result)",
        "Attestation: null (not present for this result)",
        "protocolFee=null (not_applicable: not applicable here)",
        "amount=100.000001",
        "maxDebit=101.000001",
        "minReceived=99.000001",
        "Confirmation digest: abab",
        "Expires at: 2023-11-14T22:18:20.000Z",
    ] {
        assert!(text.contains(required), "text missing {required}:\n{text}");
    }
    assert_sensitive_scan_free(&text);
    assert_eq!(bridge_report_exit_code(&simulated), 0);

    // Pending status is a valid query with partial facts: exit 0.
    let pending = pending_status_report();
    let pending_json = rendered(&pending, OutputMode::Json);
    let value: Value = serde_json::from_str(&pending_json).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["attestation"]["status"], "pending");
    assert!(value["attestation"]["attestation"].is_null());
    assert!(value["quote"].is_null());
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "quote")
    );
    let pending_text = rendered(&pending, OutputMode::Text);
    assert!(pending_text.contains("Step result: pending"));
    assert!(pending_text.contains("Quote: null (not present for this result)"));
    assert!(pending_text.contains("Next step: wait_for_attestation"));
    assert_sensitive_scan_free(&pending_json);
    assert_sensitive_scan_free(&pending_text);
    assert_eq!(bridge_report_exit_code(&pending), 0);

    // Maximum amount remains an exact decimal string, never a JSON number.
    let max_report = build_report(
        BridgeCommand::Quote,
        BridgeStepResult::Completed,
        SubmittedState::False,
        BridgeTransferStatus::Quoted,
        None,
        Some(eth_to_sol()),
        Some(BridgeMode::Fast),
        Some(UsdcAmount::new(MAX_BRIDGE_USDC_BASE_UNITS).unwrap()),
        Some(quote_known(
            eth_to_sol(),
            MAX_BRIDGE_USDC_BASE_UNITS,
            0,
            BridgeMode::Fast,
        )),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(BridgeNextStep::Approve),
        None,
        Vec::new(),
    );
    let max_json = rendered(&max_report, OutputMode::Json);
    let value: Value = serde_json::from_str(&max_json).unwrap();
    assert_eq!(value["amount"], "10000000.000000");
    assert!(value["amount"].is_string());
    assert!(value["quote"]["amount"].is_string());
    let max_text = rendered(&max_report, OutputMode::Text);
    assert!(max_text.contains("Amount: 10000000.000000"));
    assert_sensitive_scan_free(&max_json);
    assert_sensitive_scan_free(&max_text);
}

#[test]
fn submitted_states_and_exit_codes_follow_r18_contract() {
    let route = eth_to_sol();
    let simulated = simulated_burn_report(Some(quote_known(
        route,
        100_000_000,
        0,
        BridgeMode::Standard,
    )));
    let completed = golden_report();
    let pending = pending_status_report();
    let refused = refused_report();
    let unknown = submit_unknown_report();

    assert_eq!(simulated.submitted(), SubmittedState::False);
    assert_eq!(completed.submitted(), SubmittedState::True);
    assert_eq!(unknown.submitted(), SubmittedState::Unknown);
    assert_eq!(bridge_report_exit_code(&simulated), 0);
    assert_eq!(bridge_report_exit_code(&completed), 0);
    assert_eq!(bridge_report_exit_code(&pending), 0);
    assert_eq!(bridge_report_exit_code(&refused), 1);
    assert_eq!(bridge_report_exit_code(&unknown), 1);

    let json_unknown = rendered(&unknown, OutputMode::Json);
    let value: Value = serde_json::from_str(&json_unknown).unwrap();
    assert_eq!(value["submitted"], "unknown");
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["transferStatus"], "submit_unknown");
    assert_eq!(value["error"]["code"], "submit_unknown");
    let text_unknown = rendered(&unknown, OutputMode::Text);
    assert!(text_unknown.contains("Submitted: unknown"));
    assert!(text_unknown.contains("Step result: unknown"));
    assert!(text_unknown.contains("Transfer status: submit_unknown"));
    assert_sensitive_scan_free(&json_unknown);
    assert_sensitive_scan_free(&text_unknown);

    // Every non-success step result exits 1; success/query-progress results exit 0.
    for step_result in [
        BridgeStepResult::Simulated,
        BridgeStepResult::Confirmed,
        BridgeStepResult::Pending,
        BridgeStepResult::Completed,
    ] {
        let report = build_report(
            BridgeCommand::Status,
            step_result,
            SubmittedState::False,
            BridgeTransferStatus::Quoted,
            Some("transfer-0001"),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(1_000_000).unwrap()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(BridgeNextStep::CheckStatus),
            None,
            Vec::new(),
        );
        assert_eq!(
            bridge_report_exit_code(&report),
            0,
            "step result {step_result:?} should exit 0"
        );
    }
    for step_result in [
        BridgeStepResult::Refused,
        BridgeStepResult::SimulationFailed,
        BridgeStepResult::NeedsPreview,
        BridgeStepResult::Failed,
        BridgeStepResult::Rejected,
        BridgeStepResult::Unknown,
    ] {
        let report = build_report(
            BridgeCommand::Status,
            step_result,
            SubmittedState::False,
            BridgeTransferStatus::Quoted,
            Some("transfer-0001"),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(1_000_000).unwrap()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(BridgeNextStep::CheckStatus),
            None,
            Vec::new(),
        );
        assert_eq!(
            bridge_report_exit_code(&report),
            1,
            "step result {step_result:?} should exit 1"
        );
    }
    // Submit unknown and failed/unknown transfer statuses always exit 1.
    for (status, step) in [
        (
            BridgeTransferStatus::SubmitUnknown,
            BridgeStepResult::Completed,
        ),
        (BridgeTransferStatus::BurnUnknown, BridgeStepResult::Pending),
        (
            BridgeTransferStatus::ReceiveUnknown,
            BridgeStepResult::Completed,
        ),
        (BridgeTransferStatus::BurnFailed, BridgeStepResult::Pending),
        (
            BridgeTransferStatus::ReceiveFailed,
            BridgeStepResult::Completed,
        ),
        (
            BridgeTransferStatus::ManualIntervention,
            BridgeStepResult::Pending,
        ),
        (BridgeTransferStatus::Failed, BridgeStepResult::Pending),
        (BridgeTransferStatus::Rejected, BridgeStepResult::Completed),
    ] {
        let report = build_report(
            BridgeCommand::Status,
            step,
            SubmittedState::False,
            status,
            Some("transfer-0001"),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(1_000_000).unwrap()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(BridgeNextStep::CheckStatus),
            None,
            Vec::new(),
        );
        assert_eq!(
            bridge_report_exit_code(&report),
            1,
            "status {status:?} should exit 1"
        );
    }
    // Submitted unknown overrides an otherwise successful step result.
    for step in [
        BridgeStepResult::Simulated,
        BridgeStepResult::Confirmed,
        BridgeStepResult::Pending,
        BridgeStepResult::Completed,
    ] {
        let report = build_report(
            BridgeCommand::Burn,
            step,
            SubmittedState::Unknown,
            BridgeTransferStatus::BurnSimulated,
            Some("transfer-0001"),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(1_000_000).unwrap()),
            None,
            Some(evm_tx(BridgeChain::EthereumMainnet)),
            None,
            None,
            None,
            None,
            None,
            Some(BridgeNextStep::CheckStatus),
            None,
            Vec::new(),
        );
        assert_eq!(bridge_report_exit_code(&report), 1);
    }
}

#[test]
fn sensitive_output_scan_withholds_secret_material_in_text_and_json() {
    let base = simulated_burn_report(Some(quote_known(
        eth_to_sol(),
        100_000_000,
        0,
        BridgeMode::Standard,
    )));
    let long_hex = format!("0x{}", "ab".repeat(300));
    let long_base64 = "A".repeat(600);
    let markers = [
        format!("-----BEGIN {}-----", "PRIVATE KEY"),
        "seed phrase: alpha beta gamma delta".to_string(),
        "mnemonic word list present".to_string(),
        "passphrase=hunter2".to_string(),
        format!("{}{}", "private", " key material"),
        "https://user:pass@rpc.example/path?api-key=secret".to_string(),
        "authorization: Bearer topsecret".to_string(),
        "/tmp/uniclaviger-signer.sock".to_string(),
        concat!("uniclaviger_", "signer_socket").to_string(),
        long_hex,
        long_base64,
    ];
    for marker in markers {
        let report = build_report(
            base.command(),
            base.step_result(),
            base.submitted(),
            base.transfer_status(),
            base.transfer_id().map(|id| id.as_str()),
            base.route(),
            base.mode(),
            base.amount(),
            base.quote().cloned(),
            base.source_tx().cloned(),
            base.destination_tx().cloned(),
            base.message_id(),
            base.attestation().cloned(),
            base.confirmation_digest(),
            base.expires_at(),
            base.next_step(),
            base.error().cloned(),
            vec![marker],
        );
        for mode in [OutputMode::Text, OutputMode::Json] {
            match BridgeReportProjectionTask::run(&report, mode) {
                ProcessResult::Refused(error) => {
                    assert_eq!(error.code, SafeErrorCode::SensitiveInput);
                    assert_eq!(
                        error.message,
                        "output withheld: sensitive material detected"
                    );
                }
                other => panic!("expected sensitive refusal, got {other:?}"),
            }
        }
    }
}

#[test]
fn optional_diagnostics_projection_is_bounded_schema_valid_and_sensitive_scanned() {
    let schema = bridge_schema();
    let diagnostics = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::RpcRequestError,
        Some(-32602),
        Some("invalid transaction: sanitize failed".to_string()),
        vec!["Program log: Instruction: DepositForBurn".to_string()],
        Some(41763),
    )
    .unwrap();
    let report = golden_report().with_diagnostics(Some(diagnostics));
    let json = rendered(&report, OutputMode::Json);
    let value: Value = serde_json::from_str(&json).unwrap();
    validate_against_schema(&value, &schema, &schema).unwrap();
    assert_eq!(value["diagnostics"]["category"], "rpc_request_error");
    assert_eq!(value["diagnostics"]["rpcErrorCode"], -32602);
    assert_eq!(value["diagnostics"]["unitsConsumed"], 41763);
    let submit_diagnostics = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::RpcRejected,
        Some(-32000),
        Some("max fee per gas less than block base fee".to_string()),
        Vec::new(),
        None,
    )
    .unwrap()
    .with_rpc_error_data("{\"reason\":\"fee_cap_below_base_fee\"}".to_string());
    let submit_report = golden_report().with_diagnostics(Some(submit_diagnostics));
    let submit_json = rendered(&submit_report, OutputMode::Json);
    let submit_value: Value = serde_json::from_str(&submit_json).unwrap();
    validate_against_schema(&submit_value, &schema, &schema).unwrap();
    assert_eq!(submit_value["diagnostics"]["category"], "rpc_rejected");
    assert_eq!(submit_value["diagnostics"]["rpcErrorCode"], -32000);
    assert_eq!(
        submit_value["diagnostics"]["rpcErrorData"],
        "{\"reason\":\"fee_cap_below_base_fee\"}"
    );
    assert_sensitive_scan_free(&submit_json);
    let submit_text = rendered(&submit_report, OutputMode::Text);
    assert!(submit_text.contains("Diagnostics: category=rpc_rejected rpcErrorCode=-32000"));
    assert!(submit_text.contains("rpcErrorData={\"reason\":\"fee_cap_below_base_fee\"}"));
    assert_sensitive_scan_free(&submit_text);
    let iris_diagnostics = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::IrisHttpError,
        None,
        Some("Iris HTTP 403 error code: 1010".to_string()),
        Vec::new(),
        None,
    )
    .unwrap()
    .with_http_status(403);
    let iris_report = golden_report().with_diagnostics(Some(iris_diagnostics));
    let iris_json = rendered(&iris_report, OutputMode::Json);
    let iris_value: Value = serde_json::from_str(&iris_json).unwrap();
    validate_against_schema(&iris_value, &schema, &schema).unwrap();
    assert_eq!(iris_value["diagnostics"]["category"], "iris_http_error");
    assert_eq!(iris_value["diagnostics"]["httpStatus"], 403);
    assert_eq!(
        iris_value["diagnostics"]["message"],
        "Iris HTTP 403 error code: 1010"
    );
    assert_sensitive_scan_free(&iris_json);
    let iris_text = rendered(&iris_report, OutputMode::Text);
    assert!(iris_text.contains("Diagnostics: category=iris_http_error httpStatus=403"));
    assert_sensitive_scan_free(&iris_text);
    assert_eq!(
        value["diagnostics"]["message"],
        "invalid transaction: sanitize failed"
    );
    assert_eq!(value["error"], Value::Null);
    assert_sensitive_scan_free(&json);
    let text = rendered(&report, OutputMode::Text);
    assert!(text.contains("Diagnostics: category=rpc_request_error"));
    assert!(text.contains("rpcErrorCode=-32602"));
    assert!(text.contains("unitsConsumed=41763"));
    assert_sensitive_scan_free(&text);

    // Without diagnostics the optional key is absent, so old outputs and old
    // consumers remain byte-for-byte compatible.
    let plain_json = rendered(&golden_report(), OutputMode::Json);
    let plain: Value = serde_json::from_str(&plain_json).unwrap();
    assert!(plain.get("diagnostics").is_none());
    validate_against_schema(&plain, &schema, &schema).unwrap();

    // A direct report carrying a credential URL in diagnostics is refused by
    // the outward sensitive-output scan rather than echoed.
    let sensitive = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::Other,
        Some(-32000),
        Some("https://user:topsecret@rpc.example/path?api-key=topsecret".to_string()),
        Vec::new(),
        None,
    )
    .unwrap();
    let report = golden_report().with_diagnostics(Some(sensitive));
    for mode in [OutputMode::Json, OutputMode::Text] {
        match BridgeReportProjectionTask::run(&report, mode) {
            ProcessResult::Refused(error) => {
                assert_eq!(error.code, SafeErrorCode::SensitiveInput);
            }
            other => panic!("expected sensitive refusal for {mode:?}, got {other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// I02a: bridge recognition wins over position and keeps all nine commands.
// ---------------------------------------------------------------------------

fn root(argv: &[&str]) -> RootParseOutcome {
    let owned: Vec<String> = argv.iter().map(|value| value.to_string()).collect();
    parse_root_argv(&owned)
}

#[test]
fn bridge_command_recognition_wins_over_position_and_covers_all_nine_commands() {
    for command in [
        "routes", "quote", "prepare", "approve", "burn", "status", "resume", "reattest", "receive",
    ] {
        assert_eq!(root(&[command]), RootParseOutcome::Bridge, "{command}");
        assert_eq!(
            root(&[command, "--help"]),
            RootParseOutcome::Help(RootHelpTopic::Bridge),
            "{command}"
        );
        assert_eq!(
            root(&[command, "-h"]),
            RootParseOutcome::Help(RootHelpTopic::Bridge),
            "{command}"
        );
    }
    assert_eq!(
        root(&["help", "routes"]),
        RootParseOutcome::Help(RootHelpTopic::Bridge)
    );
    for argv in [
        &["routes", "repay"][..],
        &["repay", "routes"][..],
        &["deposit-collateral", "quote"][..],
        &["quote", "burn", "borrow"][..],
    ] {
        assert_eq!(root(argv), RootParseOutcome::Bridge, "{argv:?}");
    }
    assert_eq!(
        root(&["repay", "routes", "--help"]),
        RootParseOutcome::Help(RootHelpTopic::Bridge)
    );
}
