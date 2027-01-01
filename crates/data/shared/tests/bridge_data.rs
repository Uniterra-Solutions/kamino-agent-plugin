//! Contract tests for the frozen cross-chain bridge data shapes: legal and
//! illegal domains, constructor-backed deserialization, unknown reasons,
//! transfer records, previews, sealed reports and boundary checks.

use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::{ProcessResult, RenderedOutput};
use uniclaviger_data::position::{PositionReport, PreviewRecord};
use uniclaviger_data::shapes::{
    FormatVersion, MintId, RequestId, Revision, SafeErrorCode, Slot, Timestamp, WalletAddress,
};
use uniclaviger_data::signer::{
    SignMessageRequest, SignMessageRequestV2, SignedMessage, SignedMessageV2, SignerRequestV2,
    SignerResponseV2,
};
use uniclaviger_data::write::{
    ConfirmationDigest, MessageDigest, SignatureBytes, SignedTransaction, UnsignedMessage,
};
use uniclaviger_kernel::{BoundaryData, FieldVisibility, validate_data};

const ETH_USDC: &str = "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48";
const ARB_USDC: &str = "0xaf88d065e77c8cC2239327C5EDb3A432268e5831";
const TIME: i64 = 1_700_000_000_000;

fn sol(byte: u8) -> WalletAddress {
    WalletAddress::from_bytes([byte; 32])
}

fn evm(byte: u8) -> EvmAddress {
    EvmAddress::from_bytes([byte; 20]).unwrap()
}

fn mint() -> MintId {
    MintId(sol(9).to_string())
}

fn eth_to_sol() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta)
}

fn sol_to_arb() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne)
}

fn approved_routes() -> [BridgeRoute; 4] {
    [
        BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        BridgeRoute::new(BridgeChain::ArbitrumOne, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne),
    ]
}

fn solana_recipient(owner: u8, ata: u8) -> BridgeRecipient {
    let recipient =
        SolanaUsdcRecipient::new(sol(owner), mint(), sol(ata), mint(), sol(owner)).unwrap();
    BridgeRecipient::solana(recipient).unwrap()
}

fn evm_recipient() -> BridgeRecipient {
    BridgeRecipient::evm(BridgeChain::ArbitrumOne, evm(0x44)).unwrap()
}

fn evm_payer(chain: BridgeChain) -> ChainAccountAddress {
    ChainAccountAddress::evm(chain, evm(0x11)).unwrap()
}

fn message_id() -> MessageId {
    MessageId::from_bytes([3u8; 32]).unwrap()
}

fn digest() -> BridgeDigest {
    BridgeDigest::from_bytes([4u8; 32])
}

fn message_digest() -> MessageDigest {
    MessageDigest::from_bytes([5u8; 32])
}

fn evm_tx(chain: BridgeChain) -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::evm(chain, EvmTransactionHash::from_bytes([6u8; 32]).unwrap())
        .unwrap()
}

fn sol_tx() -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::solana(SignatureBytes::from_bytes([7u8; 64]))
}

fn asset_for(route: BridgeRoute) -> NativeUsdcAsset {
    match route.source() {
        BridgeChain::EthereumMainnet => NativeUsdcAsset::evm(route.source(), evm(0x22)).unwrap(),
        BridgeChain::ArbitrumOne => NativeUsdcAsset::evm(route.source(), evm(0x33)).unwrap(),
        BridgeChain::SolanaMainnetBeta => NativeUsdcAsset::solana(mint()).unwrap(),
    }
}

fn recipient_for(route: BridgeRoute) -> BridgeRecipient {
    if route.destination() == BridgeChain::SolanaMainnetBeta {
        solana_recipient(0x55, 0x66)
    } else {
        evm_recipient_for(route.destination())
    }
}

fn evm_recipient_for(chain: BridgeChain) -> BridgeRecipient {
    BridgeRecipient::evm(chain, evm(0x77)).unwrap()
}

fn payer_for(route: BridgeRoute) -> ChainAccountAddress {
    if route.source() == BridgeChain::SolanaMainnetBeta {
        ChainAccountAddress::solana(sol(0x12))
    } else {
        evm_payer(route.source())
    }
}

fn verified_for(route: BridgeRoute, amount: UsdcAmount) -> VerifiedTransferFacts {
    VerifiedTransferFacts::new(
        route.source_domain(),
        route.destination_domain(),
        asset_for(route),
        amount,
        recipient_for(route),
    )
    .unwrap()
}

fn unknown_reason() -> UnknownReason {
    UnknownReason::new(UnknownReasonCode::NotApplicable, "not needed on this step").unwrap()
}

fn quote(route: BridgeRoute, amount_units: u64, fee_bound_units: u64) -> BridgeQuote {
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
                "Solana source needs no approve",
            )
            .unwrap(),
        )
    } else {
        Fact::Known(NativeFee::new(route.source(), source_currency, 2_000).unwrap())
    };
    BridgeQuote::new(
        route,
        amount,
        if fee_bound_units == 0 {
            BridgeMode::Standard
        } else {
            BridgeMode::Fast
        },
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

fn step_record(
    step: BridgeWriteStep,
    state: BridgeStepState,
    tx: Option<BridgeTransactionIdentity>,
) -> BridgeStepRecord {
    BridgeStepRecord::new(step, state, tx, None).unwrap()
}

fn completed_record(route: BridgeRoute) -> BridgeTransferRecord {
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let burn_tx = if route.source() == BridgeChain::SolanaMainnetBeta {
        sol_tx()
    } else {
        evm_tx(route.source())
    };
    let receive_tx = if route.destination() == BridgeChain::SolanaMainnetBeta {
        sol_tx()
    } else {
        evm_tx(route.destination())
    };
    let approve = if route.source() == BridgeChain::SolanaMainnetBeta {
        step_record(BridgeWriteStep::Approve, BridgeStepState::Skipped, None)
    } else {
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::Confirmed,
            Some(evm_tx(route.source())),
        )
    };
    BridgeTransferRecord::new(
        BridgeTransferId::parse("transfer-0001").unwrap(),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Completed,
        BridgeNextStep::Complete,
        Some(burn_tx),
        Some(message_id()),
        Some(verified_for(route, amount)),
        approve,
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(if route.source() == BridgeChain::SolanaMainnetBeta {
                sol_tx()
            } else {
                evm_tx(route.source())
            }),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Confirmed,
            Some(receive_tx),
        ),
        vec![LastKnownFact::new("lastStatus", "completed", Timestamp::from_millis(TIME)).unwrap()],
        Timestamp::from_millis(TIME + 1),
    )
    .unwrap()
}

fn burn_simulated_record(route: BridgeRoute) -> BridgeTransferRecord {
    let amount = UsdcAmount::new(50_000_000).unwrap();
    let approve = if route.source() == BridgeChain::SolanaMainnetBeta {
        step_record(BridgeWriteStep::Approve, BridgeStepState::Skipped, None)
    } else {
        step_record(BridgeWriteStep::Approve, BridgeStepState::Skipped, None)
    };
    BridgeTransferRecord::new(
        BridgeTransferId::parse("transfer-0002").unwrap(),
        route,
        RequestId("request-0002".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnSimulated,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        approve,
        step_record(BridgeWriteStep::Burn, BridgeStepState::Simulated, None),
        step_record(BridgeWriteStep::Receive, BridgeStepState::NotStarted, None),
        Vec::new(),
        Timestamp::from_millis(TIME),
    )
    .unwrap()
}

fn preview_record(route: BridgeRoute, step: BridgeWriteStep) -> BridgePreviewRecord {
    let message = if step == BridgeWriteStep::Approve {
        None
    } else {
        Some(message_id())
    };
    let signature_chain = if step == BridgeWriteStep::Receive {
        route.destination()
    } else {
        route.source()
    };
    let signature = if signature_chain == BridgeChain::SolanaMainnetBeta {
        BridgeSignature::new(signature_chain, vec![1u8; 64]).unwrap()
    } else {
        BridgeSignature::new(signature_chain, vec![1u8; 65]).unwrap()
    };
    BridgePreviewRecord::new(
        digest(),
        BridgeTransferId::parse("transfer-0001").unwrap(),
        RequestId("request-0001".to_string()),
        step,
        route,
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        recipient_for(route),
        message,
        b"canonical-payload".to_vec(),
        "nonce-1",
        Timestamp::from_millis(TIME),
        Timestamp::from_millis(TIME + BRIDGE_PREVIEW_TTL_MILLIS),
        Revision::INITIAL,
        BridgePreviewState::Frozen {
            signature,
            frozen_at: Timestamp::from_millis(TIME + 1),
        },
    )
    .unwrap()
}

fn report_missing_reasons(fields: &[&str]) -> Vec<BridgeFieldReason> {
    fields
        .iter()
        .map(|field| BridgeFieldReason::new(*field, "not present for this result").unwrap())
        .collect()
}

fn simulated_report(route: BridgeRoute) -> BridgeReport {
    let quote_value = quote(route, 100_000_000, 0);
    BridgeReport::new(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some(BridgeTransferId::parse("transfer-0001").unwrap()),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote_value),
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + BRIDGE_PREVIEW_TTL_MILLIS)),
        Some(BridgeNextStep::Burn),
        None,
        vec!["public RPC can see address and transaction intent".to_string()],
        report_missing_reasons(&["sourceTx", "destinationTx", "messageId", "attestation"]),
        Timestamp::from_millis(TIME + 10),
    )
    .unwrap()
}

fn assert_valid_shape<T: BoundaryData>() {
    assert_eq!(validate_data(&T::DATA_SPEC), Ok(()));
}

#[test]
fn every_bridge_shape_is_declared_and_private_invariants_hold() {
    // Constants are bridge-specific and never reuse position constants.
    assert_eq!(BRIDGE_OUTPUT_SCHEMA_VERSION, "bridge-output/v1");
    assert_eq!(BRIDGE_TRANSFER_SCHEMA_VERSION, "bridge-transfer/v1");
    assert_eq!(BRIDGE_PREVIEW_SCHEMA_VERSION, "bridge-preview/v1");
    assert_eq!(
        BRIDGE_CONFIRMATION_DOMAIN,
        "uniclaviger-bridge-confirmation/v1"
    );
    assert_eq!(BRIDGE_PREVIEW_TTL_MILLIS, 300_000);
    assert_eq!(BRIDGE_TRANSFER_NAMESPACE, "bridge-transfers/v1");
    assert_eq!(BRIDGE_PREVIEW_NAMESPACE, "bridge-previews/v1");
    assert_eq!(MAX_USDC_DECIMALS, 6);
    assert_eq!(USDC_BASE_UNITS_PER_USD, 1_000_000);
    assert_eq!(MAX_BRIDGE_USDC_BASE_UNITS, 10_000_000_000_000);
    assert_eq!(CCTP_DOMAIN_ETHEREUM, 0);
    assert_eq!(CCTP_DOMAIN_ARBITRUM, 3);
    assert_eq!(CCTP_DOMAIN_SOLANA, 5);
    assert_eq!(EVM_CHAIN_ID_ETHEREUM, 1);
    assert_eq!(EVM_CHAIN_ID_ARBITRUM, 42_161);

    assert_valid_shape::<BridgeChain>();
    assert_valid_shape::<CctpDomain>();
    assert_valid_shape::<BridgeRoute>();
    assert_valid_shape::<EvmAddress>();
    assert_valid_shape::<EvmTransactionHash>();
    assert_valid_shape::<BridgeDigest>();
    assert_valid_shape::<MessageId>();
    assert_valid_shape::<UsdcAmount>();
    assert_valid_shape::<UsdcFee>();
    assert_valid_shape::<BridgeMode>();
    assert_valid_shape::<BridgeCommand>();
    assert_valid_shape::<BridgeWriteStep>();
    assert_valid_shape::<BridgeStepResult>();
    assert_valid_shape::<BridgeTransferStatus>();
    assert_valid_shape::<BridgeNextStep>();
    assert_valid_shape::<BridgeStage>();
    assert_valid_shape::<BridgeErrorCode>();
    assert_valid_shape::<BridgeError>();
    assert_valid_shape::<UnknownReasonCode>();
    assert_valid_shape::<UnknownReason>();
    assert_valid_shape::<Fact<UsdcFee>>();
    assert_valid_shape::<Fact<NativeFee>>();
    assert_valid_shape::<NativeCurrency>();
    assert_valid_shape::<NativeFee>();
    assert_valid_shape::<SolanaRentEstimate>();
    assert_valid_shape::<BridgeQuote>();
    assert_valid_shape::<ChainAddress>();
    assert_valid_shape::<ChainAccountAddress>();
    assert_valid_shape::<SolanaUsdcRecipient>();
    assert_valid_shape::<BridgeRecipientAddress>();
    assert_valid_shape::<BridgeRecipient>();
    assert_valid_shape::<NativeUsdcAsset>();
    assert_valid_shape::<BurnMessage>();
    assert_valid_shape::<IrisAttestationStatus>();
    assert_valid_shape::<IrisAttestation>();
    assert_valid_shape::<SimulationResultKind>();
    assert_valid_shape::<SimulationResult>();
    assert_valid_shape::<BridgeStateDiff>();
    assert_valid_shape::<BridgeSimulationReceipt>();
    assert_valid_shape::<BridgeStepRecord>();
    assert_valid_shape::<BridgeStepState>();
    assert_valid_shape::<BridgeTransactionKind>();
    assert_valid_shape::<BridgeTransactionIdentity>();
    assert_valid_shape::<FrozenSignedBytes>();
    assert_valid_shape::<LastKnownFact>();
    assert_valid_shape::<VerifiedTransferFacts>();
    assert_valid_shape::<BridgeTransferId>();
    assert_valid_shape::<BridgeTransferRecord>();
    assert_valid_shape::<BridgeSignature>();
    assert_valid_shape::<BridgePreviewState>();
    assert_valid_shape::<BridgePreviewRecord>();
    assert_valid_shape::<SubmittedState>();
    assert_valid_shape::<BridgeFieldReason>();
    assert_valid_shape::<BridgeSimulationDiagnosticCategory>();
    assert_valid_shape::<BridgeSimulationDiagnostics>();
    assert_valid_shape::<BridgeReport>();

    for shape in [
        BridgeRoute::DATA_SPEC,
        EvmAddress::DATA_SPEC,
        EvmTransactionHash::DATA_SPEC,
        BridgeDigest::DATA_SPEC,
        MessageId::DATA_SPEC,
        UsdcAmount::DATA_SPEC,
        UsdcFee::DATA_SPEC,
        BridgeError::DATA_SPEC,
        UnknownReason::DATA_SPEC,
        NativeFee::DATA_SPEC,
        SolanaRentEstimate::DATA_SPEC,
        BridgeQuote::DATA_SPEC,
        ChainAccountAddress::DATA_SPEC,
        SolanaUsdcRecipient::DATA_SPEC,
        BridgeRecipient::DATA_SPEC,
        NativeUsdcAsset::DATA_SPEC,
        BurnMessage::DATA_SPEC,
        IrisAttestation::DATA_SPEC,
        SimulationResult::DATA_SPEC,
        BridgeStateDiff::DATA_SPEC,
        BridgeSimulationReceipt::DATA_SPEC,
        BridgeStepRecord::DATA_SPEC,
        BridgeTransactionIdentity::DATA_SPEC,
        FrozenSignedBytes::DATA_SPEC,
        LastKnownFact::DATA_SPEC,
        VerifiedTransferFacts::DATA_SPEC,
        BridgeTransferId::DATA_SPEC,
        BridgeTransferRecord::DATA_SPEC,
        BridgeSignature::DATA_SPEC,
        BridgePreviewRecord::DATA_SPEC,
        BridgeFieldReason::DATA_SPEC,
        BridgeSimulationDiagnostics::DATA_SPEC,
        BridgeReport::DATA_SPEC,
    ] {
        assert!(
            shape
                .fields
                .iter()
                .all(|field| field.visibility == FieldVisibility::Private),
            "{} exposes a public field",
            shape.name
        );
        for field in shape.fields {
            let lower = field.name.to_ascii_lowercase();
            assert!(
                !lower.contains("private_key")
                    && !lower.contains("passphrase")
                    && !lower.contains("mnemonic")
                    && !lower.contains("secret"),
                "{} exposes secret-like field {}",
                shape.name,
                field.name
            );
        }
    }

    // The pure data module contains no I/O, clock, network, ABI or judgement
    // helpers; only declarations, constructors and getters.
    let source = include_str!("../src/bridge.rs");
    for forbidden in [
        "std::fs",
        "std::net",
        "std::time",
        "SystemTime",
        "Instant",
        "reqwest",
        "ureq",
        "openssl",
        "private_key",
        "passphrase",
        "mnemonic",
    ] {
        assert!(
            !source.contains(forbidden),
            "bridge data source contains forbidden boundary token {forbidden}"
        );
    }
}

#[test]
fn chains_domains_and_routes_only_allow_four_bidirectional_usdc_routes() {
    assert_eq!(BridgeChain::ALL.len(), 3);
    for chain in BridgeChain::ALL {
        let json = serde_json::to_string(chain).unwrap();
        assert_eq!(serde_json::from_str::<BridgeChain>(&json).unwrap(), *chain);
        assert_eq!(chain.domain().chain(), *chain);
    }
    assert_eq!(
        BridgeChain::EthereumMainnet.domain(),
        CctpDomain::new(0).unwrap()
    );
    assert_eq!(
        BridgeChain::ArbitrumOne.domain(),
        CctpDomain::new(3).unwrap()
    );
    assert_eq!(
        BridgeChain::SolanaMainnetBeta.domain(),
        CctpDomain::new(5).unwrap()
    );
    assert_eq!(
        CctpDomain::new(1).unwrap_err().code,
        SafeErrorCode::InvalidInput
    );
    assert!(serde_json::from_str::<CctpDomain>("1").is_err());
    assert!(serde_json::from_str::<CctpDomain>("\"0\"").is_err());
    assert_eq!(CctpDomain::new(3).unwrap().get(), 3);
    assert_eq!(BridgeChain::EthereumMainnet.evm_chain_id(), Some(1));
    assert_eq!(BridgeChain::ArbitrumOne.evm_chain_id(), Some(42_161));
    assert_eq!(BridgeChain::SolanaMainnetBeta.evm_chain_id(), None);

    let routes = approved_routes();
    assert_eq!(routes.len(), 4);
    for route in routes {
        let json = serde_json::to_string(&route).unwrap();
        assert_eq!(serde_json::from_str::<BridgeRoute>(&json).unwrap(), route);
        assert_eq!(route.source_domain().chain(), route.source());
        assert_eq!(route.destination_domain().chain(), route.destination());
    }
    assert!(
        serde_json::from_str::<BridgeRoute>(
            r#"{"source":"ethereum-mainnet","destination":"solana-mainnet-beta","extra":1}"#
        )
        .is_err()
    );
}

#[test]
fn native_usdc_amount_and_fee_enforce_precision_range_and_boundary() {
    for (text, units) in [
        ("0.000001", 1u64),
        ("1", 1_000_000),
        ("1.5", 1_500_000),
        ("1.234567", 1_234_567),
        ("100", 100_000_000),
        ("10000000", MAX_BRIDGE_USDC_BASE_UNITS),
        ("10000000.000000", MAX_BRIDGE_USDC_BASE_UNITS),
    ] {
        let amount = UsdcAmount::parse_decimal(text).unwrap();
        assert_eq!(amount.base_units(), units);
        assert_eq!(UsdcAmount::new(units).unwrap(), amount);
        let canonical = amount.to_decimal_string();
        assert_eq!(UsdcAmount::parse_decimal(&canonical).unwrap(), amount);
        let json = serde_json::to_string(&amount).unwrap();
        assert_eq!(json, format!("\"{canonical}\""));
        assert_eq!(serde_json::from_str::<UsdcAmount>(&json).unwrap(), amount);
        assert_eq!(amount.to_string(), canonical);
    }
    assert_eq!(
        UsdcAmount::new(1_000_000).unwrap().to_decimal_string(),
        "1.000000"
    );

    for bad in [
        "",
        "0",
        "0.0",
        "0.000000",
        "-1",
        "-0.000001",
        "+1",
        "01",
        "1.",
        ".1",
        "1.0000001",
        "1.1234567",
        "1e6",
        "1,000",
        " 1",
        "1 ",
        "10000000.000001",
        "10000001",
        "18446744073709551615",
        "abc",
    ] {
        let error = UsdcAmount::parse_decimal(bad).unwrap_err();
        assert_eq!(error.code, SafeErrorCode::InvalidInput, "input {bad}");
    }
    assert!(UsdcAmount::new(0).is_err());
    assert!(UsdcAmount::new(MAX_BRIDGE_USDC_BASE_UNITS).is_ok());
    assert!(UsdcAmount::new(MAX_BRIDGE_USDC_BASE_UNITS + 1).is_err());
    assert!(serde_json::from_str::<UsdcAmount>("\"0\"").is_err());
    assert!(serde_json::from_str::<UsdcAmount>("\"-1\"").is_err());
    assert!(serde_json::from_str::<UsdcAmount>("1").is_err());
    assert!(serde_json::from_str::<UsdcAmount>("\"10000000.000001\"").is_err());

    let zero_fee = UsdcFee::parse_decimal("0").unwrap();
    assert_eq!(zero_fee, UsdcFee::ZERO);
    assert_eq!(zero_fee.to_decimal_string(), "0.000000");
    assert_eq!(
        UsdcFee::parse_decimal("10000000").unwrap().base_units(),
        MAX_BRIDGE_USDC_BASE_UNITS
    );
    assert!(UsdcFee::parse_decimal("0.0000001").is_err());
    assert!(UsdcFee::parse_decimal("-0.1").is_err());
    assert!(UsdcFee::parse_decimal("10000000.000001").is_err());
    let json = serde_json::to_string(&zero_fee).unwrap();
    assert_eq!(serde_json::from_str::<UsdcFee>(&json).unwrap(), zero_fee);
}

#[test]
fn addresses_evm_hashes_and_solana_ata_reject_zero_wrong_family_and_mismatch() {
    let parsed = EvmAddress::parse(ETH_USDC).unwrap();
    assert_eq!(
        parsed.as_str(),
        "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48"
    );
    assert_eq!(EvmAddress::parse(parsed.as_str()).unwrap(), parsed);
    assert_eq!(
        serde_json::from_str::<EvmAddress>(&format!("\"{}\"", parsed.as_str())).unwrap(),
        parsed
    );
    assert!(EvmAddress::parse(ARB_USDC).is_ok());
    assert!(EvmAddress::parse("0x0000000000000000000000000000000000000000").is_err());
    assert!(EvmAddress::parse("0x").is_err());
    assert!(EvmAddress::parse("a0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").is_err());
    assert!(EvmAddress::parse("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB4").is_err());
    assert!(EvmAddress::parse("0xZZb86991c6218b36c1d19d4a2e9eb0ce3606eb48").is_err());
    assert!(EvmAddress::from_bytes([0u8; 20]).is_err());
    assert!(serde_json::from_str::<EvmAddress>("\"0x0\"").is_err());

    let hash = EvmTransactionHash::parse(
        "0x1111111111111111111111111111111111111111111111111111111111111111",
    )
    .unwrap();
    assert_eq!(
        EvmTransactionHash::parse(&hash.as_str().to_uppercase().replace("0X", "0x")).unwrap(),
        hash
    );
    assert!(
        EvmTransactionHash::parse(
            "0x0000000000000000000000000000000000000000000000000000000000000000"
        )
        .is_err()
    );
    assert!(EvmTransactionHash::parse("0x1234").is_err());
    assert!(serde_json::from_str::<EvmTransactionHash>("\"0x12\"").is_err());

    let evm_addr = evm(1);
    assert!(ChainAccountAddress::evm(BridgeChain::EthereumMainnet, evm_addr.clone()).is_ok());
    assert!(ChainAccountAddress::evm(BridgeChain::SolanaMainnetBeta, evm_addr.clone()).is_err());
    assert!(
        ChainAccountAddress::new(BridgeChain::EthereumMainnet, ChainAddress::Solana(sol(1)),)
            .is_err()
    );
    assert!(
        ChainAccountAddress::new(
            BridgeChain::SolanaMainnetBeta,
            ChainAddress::Evm(evm_addr.clone()),
        )
        .is_err()
    );
    let payer = ChainAccountAddress::evm(BridgeChain::ArbitrumOne, evm_addr.clone()).unwrap();
    let json = serde_json::to_string(&payer).unwrap();
    assert_eq!(
        serde_json::from_str::<ChainAccountAddress>(&json).unwrap(),
        payer
    );
    assert!(serde_json::from_str::<ChainAccountAddress>(
        r#"{"chain":"solana-mainnet-beta","address":{"kind":"evm","value":"0x1111111111111111111111111111111111111111"}}"#
    )
    .is_err());

    // Solana ATA mint/owner mismatch is rejected on construction and JSON.
    let owner = sol(10);
    let ata = sol(11);
    let native_mint = mint();
    let other_mint = MintId(sol(12).to_string());
    assert!(
        SolanaUsdcRecipient::new(
            owner.clone(),
            native_mint.clone(),
            ata.clone(),
            other_mint.clone(),
            owner.clone(),
        )
        .is_err()
    );
    assert!(
        SolanaUsdcRecipient::new(
            owner.clone(),
            native_mint.clone(),
            ata.clone(),
            native_mint.clone(),
            sol(13),
        )
        .is_err()
    );
    assert!(
        SolanaUsdcRecipient::new(
            owner.clone(),
            native_mint.clone(),
            owner.clone(),
            native_mint.clone(),
            owner.clone(),
        )
        .is_err()
    );
    assert!(
        SolanaUsdcRecipient::new(
            owner.clone(),
            MintId("not-a-mint".to_string()),
            ata.clone(),
            MintId("not-a-mint".to_string()),
            owner.clone(),
        )
        .is_err()
    );
    let token_account = SolanaUsdcRecipient::new(
        owner.clone(),
        native_mint.clone(),
        ata.clone(),
        native_mint.clone(),
        owner.clone(),
    )
    .unwrap();
    let json = serde_json::to_string(&token_account).unwrap();
    assert_eq!(
        serde_json::from_str::<SolanaUsdcRecipient>(&json).unwrap(),
        token_account
    );
    let forged = format!(
        r#"{{"owner":"{}","usdcMint":"{}","ata":"{}","ataMint":"{}","ataOwner":"{}"}}"#,
        owner, native_mint.0, ata, other_mint.0, owner
    );
    assert!(serde_json::from_str::<SolanaUsdcRecipient>(&forged).is_err());
    let forged_owner = format!(
        r#"{{"owner":"{}","usdcMint":"{}","ata":"{}","ataMint":"{}","ataOwner":"{}"}}"#,
        owner,
        native_mint.0,
        ata,
        native_mint.0,
        sol(13)
    );
    assert!(serde_json::from_str::<SolanaUsdcRecipient>(&forged_owner).is_err());

    let recipient = solana_recipient(20, 21);
    assert!(BridgeRecipient::evm(BridgeChain::SolanaMainnetBeta, evm_addr.clone()).is_err());
    assert!(
        BridgeRecipient::solana(
            SolanaUsdcRecipient::new(sol(20), mint(), sol(21), mint(), sol(20)).unwrap()
        )
        .is_ok()
    );
    let json = serde_json::to_string(&recipient).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeRecipient>(&json).unwrap(),
        recipient
    );
    let wrong_recipient = format!(
        r#"{{"chain":"ethereum-mainnet","address":{}}}"#,
        serde_json::to_string(recipient.address()).unwrap()
    );
    assert!(serde_json::from_str::<BridgeRecipient>(&wrong_recipient).is_err());

    let asset = NativeUsdcAsset::evm(BridgeChain::EthereumMainnet, evm_addr.clone()).unwrap();
    assert!(NativeUsdcAsset::new(BridgeChain::ArbitrumOne, ChainAddress::Solana(sol(1)),).is_err());
    assert!(NativeUsdcAsset::solana(MintId("bad".to_string())).is_err());
    let json = serde_json::to_string(&asset).unwrap();
    assert_eq!(
        serde_json::from_str::<NativeUsdcAsset>(&json).unwrap(),
        asset
    );

    let frozen = FrozenSignedBytes::new(
        BridgeChain::EthereumMainnet,
        vec![1, 2, 3],
        message_digest(),
    )
    .unwrap();
    let json = serde_json::to_string(&frozen).unwrap();
    assert_eq!(
        serde_json::from_str::<FrozenSignedBytes>(&json).unwrap(),
        frozen
    );
    assert!(
        FrozenSignedBytes::new(BridgeChain::EthereumMainnet, Vec::new(), message_digest()).is_err()
    );
    assert!(
        FrozenSignedBytes::new(
            BridgeChain::EthereumMainnet,
            vec![0u8; MAX_BRIDGE_TRANSACTION_BYTES + 1],
            message_digest()
        )
        .is_err()
    );

    let tx = evm_tx(BridgeChain::EthereumMainnet);
    let json = serde_json::to_string(&tx).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeTransactionIdentity>(&json).unwrap(),
        tx
    );
    assert!(
        BridgeTransactionIdentity::evm(
            BridgeChain::SolanaMainnetBeta,
            EvmTransactionHash::from_bytes([1; 32]).unwrap()
        )
        .is_err()
    );
    assert!(
        BridgeTransactionIdentity::new(
            BridgeChain::EthereumMainnet,
            BridgeTransactionKind::SolanaSignature(SignatureBytes::from_bytes([1u8; 64])),
        )
        .is_err()
    );
}

#[test]
fn burn_message_binds_domains_asset_amount_recipient_and_message_id() {
    let route = eth_to_sol();
    let asset = asset_for(route);
    let recipient = recipient_for(route);
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let message = BurnMessage::new(
        route.source_domain(),
        route.destination_domain(),
        asset.clone(),
        amount,
        recipient.clone(),
        message_id(),
    )
    .unwrap();
    assert_eq!(message.source_domain(), route.source_domain());
    assert_eq!(message.destination_domain(), route.destination_domain());
    assert_eq!(message.asset(), &asset);
    assert_eq!(message.amount(), amount);
    assert_eq!(message.recipient(), &recipient);
    assert_eq!(message.message_id(), message_id());
    let json = serde_json::to_string(&message).unwrap();
    assert_eq!(serde_json::from_str::<BurnMessage>(&json).unwrap(), message);

    // Wrong domain pairing, asset chain, recipient chain and zero message id.
    assert!(
        BurnMessage::new(
            route.source_domain(),
            route.source_domain(),
            asset.clone(),
            amount,
            recipient.clone(),
            message_id(),
        )
        .is_err()
    );
    assert!(
        BurnMessage::new(
            BridgeChain::EthereumMainnet.domain(),
            BridgeChain::ArbitrumOne.domain(),
            asset.clone(),
            amount,
            recipient.clone(),
            message_id(),
        )
        .is_err()
    );
    let wrong_asset = asset_for(sol_to_arb());
    assert!(
        BurnMessage::new(
            route.source_domain(),
            route.destination_domain(),
            wrong_asset,
            amount,
            recipient.clone(),
            message_id(),
        )
        .is_err()
    );
    let wrong_recipient = evm_recipient();
    assert!(
        BurnMessage::new(
            route.source_domain(),
            route.destination_domain(),
            asset.clone(),
            amount,
            wrong_recipient,
            message_id(),
        )
        .is_err()
    );
    assert!(MessageId::from_bytes([0u8; 32]).is_err());
    assert!(MessageId::parse_hex(&"00".repeat(32)).is_err());
    assert!(MessageId::parse_hex("bad").is_err());
    assert!(serde_json::from_str::<MessageId>(&format!("\"{}\"", "00".repeat(32))).is_err());
    let id_json = serde_json::to_string(&message_id()).unwrap();
    assert_eq!(
        serde_json::from_str::<MessageId>(&id_json).unwrap(),
        message_id()
    );

    // Tampered JSON with a wrong recipient chain must fail through TryFrom.
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["recipient"] = serde_json::to_value(evm_recipient()).unwrap();
    assert!(serde_json::from_value::<BurnMessage>(value).is_err());
}

#[test]
fn facts_and_attestation_never_use_zero_or_option_as_unknown() {
    let reason = unknown_reason();
    let known: Fact<UsdcFee> = Fact::Known(UsdcFee::ZERO);
    let unknown: Fact<UsdcFee> = Fact::Unknown(reason.clone());
    assert_eq!(known.known(), Some(&UsdcFee::ZERO));
    assert_eq!(known.unknown_reason(), None);
    assert_eq!(unknown.known(), None);
    assert_eq!(unknown.unknown_reason(), Some(&reason));
    let json = serde_json::to_string(&unknown).unwrap();
    assert_eq!(
        serde_json::from_str::<Fact<UsdcFee>>(&json).unwrap(),
        unknown
    );
    assert!(serde_json::from_str::<Fact<UsdcFee>>(r#"{"kind":"unknown"}"#).is_err());
    assert!(
        serde_json::from_str::<Fact<UsdcFee>>(
            r#"{"kind":"unknown","value":{"code":"not_queried","message":""}}"#
        )
        .is_err()
    );
    assert!(UnknownReason::new(UnknownReasonCode::TimedOut, "").is_err());
    assert!(UnknownReason::new(UnknownReasonCode::TimedOut, "bad\nreason").is_err());
    let json = serde_json::to_string(&reason).unwrap();
    assert_eq!(
        serde_json::from_str::<UnknownReason>(&json).unwrap(),
        reason
    );

    let pending = IrisAttestation::new(
        message_id(),
        IrisAttestationStatus::Pending,
        None,
        Timestamp::from_millis(TIME),
        Some(
            UnknownReason::new(
                UnknownReasonCode::PendingAttestation,
                "Iris has no proof yet",
            )
            .unwrap(),
        ),
    )
    .unwrap();
    let json = serde_json::to_string(&pending).unwrap();
    assert_eq!(
        serde_json::from_str::<IrisAttestation>(&json).unwrap(),
        pending
    );
    assert!(
        IrisAttestation::new(
            message_id(),
            IrisAttestationStatus::Pending,
            None,
            Timestamp::from_millis(TIME),
            None,
        )
        .is_err()
    );
    assert!(
        IrisAttestation::new(
            message_id(),
            IrisAttestationStatus::RateLimited,
            Some(vec![1]),
            Timestamp::from_millis(TIME),
            Some(unknown_reason()),
        )
        .is_err()
    );
    assert!(
        IrisAttestation::new(
            message_id(),
            IrisAttestationStatus::Ready,
            None,
            Timestamp::from_millis(TIME),
            None,
        )
        .is_err()
    );
    assert!(
        IrisAttestation::new(
            message_id(),
            IrisAttestationStatus::Ready,
            Some(Vec::new()),
            Timestamp::from_millis(TIME),
            None,
        )
        .is_err()
    );
    assert!(
        IrisAttestation::new(
            message_id(),
            IrisAttestationStatus::Ready,
            Some(vec![1, 2, 3]),
            Timestamp::from_millis(TIME),
            Some(unknown_reason()),
        )
        .is_err()
    );
    let ready = IrisAttestation::new(
        message_id(),
        IrisAttestationStatus::Ready,
        Some(vec![1, 2, 3]),
        Timestamp::from_millis(TIME),
        None,
    )
    .unwrap();
    let json = serde_json::to_string(&ready).unwrap();
    assert_eq!(
        serde_json::from_str::<IrisAttestation>(&json).unwrap(),
        ready
    );
    for status in [
        IrisAttestationStatus::Pending,
        IrisAttestationStatus::Ready,
        IrisAttestationStatus::Expired,
        IrisAttestationStatus::FastExpired,
        IrisAttestationStatus::RateLimited,
        IrisAttestationStatus::Unavailable,
    ] {
        let json = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<IrisAttestationStatus>(&json).unwrap(),
            status
        );
    }
    assert!(
        serde_json::from_str::<IrisAttestation>(r#"{"messageId":"00","status":"ready"}"#).is_err()
    );
}

#[test]
fn quote_enforces_fee_bound_net_positive_known_unknown_and_roundtrip() {
    let route = eth_to_sol();
    let quote_value = quote(route, 100_000_000, 0);
    assert_eq!(quote_value.route(), route);
    assert_eq!(quote_value.amount(), UsdcAmount::new(100_000_000).unwrap());
    assert_eq!(quote_value.mode(), BridgeMode::Standard);
    assert_eq!(quote_value.fee_bound(), UsdcFee::ZERO);
    assert_eq!(
        quote_value.max_debit(),
        UsdcAmount::new(100_000_000).unwrap()
    );
    assert_eq!(
        quote_value.min_received(),
        UsdcAmount::new(100_000_000).unwrap()
    );
    assert_eq!(quote_value.protocol_fee().known(), Some(&UsdcFee::ZERO));
    let json = serde_json::to_string(&quote_value).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeQuote>(&json).unwrap(),
        quote_value
    );

    let fast = quote(route, 100_000_000, 1_000_000);
    assert_eq!(fast.mode(), BridgeMode::Fast);
    assert_eq!(fast.max_debit(), UsdcAmount::new(101_000_000).unwrap());
    assert_eq!(fast.min_received(), UsdcAmount::new(99_000_000).unwrap());
    let json = serde_json::to_string(&fast).unwrap();
    assert_eq!(serde_json::from_str::<BridgeQuote>(&json).unwrap(), fast);

    // Amount/fee-bound/max-debit/min-received policy lives in bridge-transfer
    // CheckProtocolAmount; data records the explicit checked bounds only.
    // Known native fee must match its chain.
    assert!(
        BridgeQuote::new(
            route,
            UsdcAmount::new(10_000_000).unwrap(),
            BridgeMode::Standard,
            Fact::Known(UsdcFee::ZERO),
            UsdcFee::ZERO,
            UsdcAmount::new(10_000_000).unwrap(),
            UsdcAmount::new(10_000_000).unwrap(),
            Fact::Known(
                NativeFee::new(BridgeChain::ArbitrumOne, NativeCurrency::Eth, 1_000).unwrap()
            ),
            Fact::Unknown(unknown_reason()),
            Fact::Unknown(unknown_reason()),
            Fact::Unknown(unknown_reason()),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    // Explicit max debit / min received records round-trip through JSON.
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["maxDebit"] = serde_json::Value::String("100.000000".to_string());
    assert!(serde_json::from_value::<BridgeQuote>(value).is_ok());

    // Unknown fees keep their reason and serialize explicitly.
    let unknown_quote = BridgeQuote::new(
        route,
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        Fact::Known(UsdcFee::ZERO),
        UsdcFee::ZERO,
        UsdcAmount::new(100_000_000).unwrap(),
        UsdcAmount::new(100_000_000).unwrap(),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Fact::Unknown(unknown_reason()),
        Timestamp::from_millis(TIME),
    )
    .unwrap();
    let json = serde_json::to_string(&unknown_quote).unwrap();
    assert!(json.contains("unknown"));
    assert!(json.contains("not_applicable"));
    assert_eq!(
        serde_json::from_str::<BridgeQuote>(&json).unwrap(),
        unknown_quote
    );

    assert!(NativeFee::new(BridgeChain::EthereumMainnet, NativeCurrency::Sol, 1).is_err());
    assert!(NativeFee::new(BridgeChain::EthereumMainnet, NativeCurrency::Eth, 0).is_err());
    assert!(SolanaRentEstimate::new(0, 1).is_err());
    assert!(SolanaRentEstimate::new(1, 0).is_err());
    assert!(
        serde_json::from_str::<NativeFee>(
            r#"{"chain":"solana-mainnet-beta","currency":"eth","baseUnits":1}"#
        )
        .is_err()
    );
}

#[test]
fn simulation_receipts_bind_step_digest_message_slot_result_and_diffs() {
    let route = eth_to_sol();
    let diff = BridgeStateDiff::new(route.source(), payer_for(route), vec![1], vec![2]).unwrap();
    let json = serde_json::to_string(&diff).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeStateDiff>(&json).unwrap(),
        diff
    );
    assert!(
        BridgeStateDiff::new(route.source(), payer_for(sol_to_arb()), vec![1], vec![2]).is_err()
    );
    assert!(BridgeStateDiff::new(route.source(), payer_for(route), vec![1], vec![1]).is_err());
    assert!(
        BridgeStateDiff::new(
            route.source(),
            payer_for(route),
            vec![0; MAX_BRIDGE_STATE_DIFF_BYTES + 1],
            vec![1]
        )
        .is_err()
    );

    let succeeded = SimulationResult::succeeded();
    assert_eq!(succeeded.kind(), SimulationResultKind::Succeeded);
    assert_eq!(succeeded.reason(), None);
    let reverted = SimulationResult::reverted("slippage bound exceeded").unwrap();
    assert_eq!(reverted.reason(), Some("slippage bound exceeded"));
    assert!(SimulationResult::reverted("").is_err());
    assert!(SimulationResult::new(SimulationResultKind::Succeeded, Some("x".to_string())).is_err());
    assert!(SimulationResult::new(SimulationResultKind::Reverted, None).is_err());
    let json = serde_json::to_string(&reverted).unwrap();
    assert_eq!(
        serde_json::from_str::<SimulationResult>(&json).unwrap(),
        reverted
    );

    let approve = BridgeSimulationReceipt::new(
        BridgeWriteStep::Approve,
        digest(),
        None,
        None,
        Slot(42),
        succeeded.clone(),
        vec![diff.clone()],
    )
    .unwrap();
    let json = serde_json::to_string(&approve).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeSimulationReceipt>(&json).unwrap(),
        approve
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Approve,
            digest(),
            Some(message_digest()),
            None,
            Slot(42),
            succeeded.clone(),
            vec![diff.clone()],
        )
        .is_err()
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Burn,
            digest(),
            None,
            Some(message_id()),
            Slot(42),
            succeeded.clone(),
            vec![diff.clone()],
        )
        .is_err()
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Burn,
            digest(),
            Some(message_digest()),
            None,
            Slot(42),
            succeeded.clone(),
            vec![diff.clone()],
        )
        .is_err()
    );
    let burn = BridgeSimulationReceipt::new(
        BridgeWriteStep::Burn,
        digest(),
        Some(message_digest()),
        Some(message_id()),
        Slot(42),
        succeeded.clone(),
        vec![diff.clone()],
    )
    .unwrap();
    let json = serde_json::to_string(&burn).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeSimulationReceipt>(&json).unwrap(),
        burn
    );

    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Receive,
            digest(),
            Some(message_digest()),
            Some(message_id()),
            Slot(0),
            succeeded.clone(),
            vec![diff.clone()],
        )
        .is_err()
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Burn,
            digest(),
            Some(message_digest()),
            Some(message_id()),
            Slot(42),
            succeeded,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Burn,
            digest(),
            Some(message_digest()),
            Some(message_id()),
            Slot(42),
            reverted,
            vec![diff.clone()],
        )
        .is_err()
    );
    assert!(
        BridgeSimulationReceipt::new(
            BridgeWriteStep::Burn,
            digest(),
            Some(message_digest()),
            Some(message_id()),
            Slot(42),
            SimulationResult::succeeded(),
            vec![diff.clone(), diff],
        )
        .is_err()
    );
}

#[test]
fn transfer_record_checked_construction_serde_and_consistency() {
    for route in approved_routes() {
        let record = completed_record(route);
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(
            serde_json::from_str::<BridgeTransferRecord>(&json).unwrap(),
            record
        );
        assert_eq!(record.status(), BridgeTransferStatus::Completed);
        assert_eq!(record.next_step(), BridgeNextStep::Complete);
        assert_eq!(
            record.schema_version(),
            &FormatVersion::new(BRIDGE_TRANSFER_SCHEMA_VERSION)
        );
        assert!(record.verified().is_some());
        assert!(record.burn_tx().is_some());
        assert_eq!(record.message_id(), Some(message_id()));
        assert_eq!(record.last_known().len(), 1);

        let simulated = burn_simulated_record(route);
        let json = serde_json::to_string(&simulated).unwrap();
        assert_eq!(
            serde_json::from_str::<BridgeTransferRecord>(&json).unwrap(),
            simulated
        );
        assert!(simulated.burn_tx().is_none());
        assert!(simulated.verified().is_none());
    }

    let route = eth_to_sol();
    let record = completed_record(route);
    let json = serde_json::to_string(&record).unwrap();

    // Wrong schema version, missing field and forged status fail closed.
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::Value::String("bridge-transfer/v2".to_string());
    assert!(serde_json::from_value::<BridgeTransferRecord>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value.as_object_mut().unwrap().remove("burnTx");
    assert!(serde_json::from_value::<BridgeTransferRecord>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["status"] = serde_json::Value::String("burn_simulated".to_string());
    assert!(serde_json::from_value::<BridgeTransferRecord>(value).is_err());

    // Transfer id cannot escape its store path component.
    for bad in ["", "../escape", "a/b", "a b", ".", "a.b", "-", "_"] {
        assert!(BridgeTransferId::parse(bad).is_err(), "id {bad}");
    }
    assert!(BridgeTransferId::parse("transfer-0001_A").is_ok());
    let id_json = serde_json::to_string(&BridgeTransferId::parse("transfer-1").unwrap()).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeTransferId>(&id_json)
            .unwrap()
            .as_str(),
        "transfer-1"
    );

    // Completed without receive tx/message/verified is rejected.
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let approve = step_record(BridgeWriteStep::Approve, BridgeStepState::Skipped, None);
    let burn_confirmed = step_record(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(evm_tx(BridgeChain::EthereumMainnet)),
    );
    let receive_not_started =
        step_record(BridgeWriteStep::Receive, BridgeStepState::NotStarted, None);
    assert!(
        BridgeTransferRecord::new(
            BridgeTransferId::parse("transfer-1").unwrap(),
            route,
            RequestId("request-1".to_string()),
            payer_for(route),
            recipient_for(route),
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            BridgeTransferStatus::Completed,
            BridgeNextStep::Complete,
            Some(evm_tx(BridgeChain::EthereumMainnet)),
            Some(message_id()),
            Some(verified_for(route, amount)),
            approve.clone(),
            burn_confirmed.clone(),
            receive_not_started.clone(),
            Vec::new(),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    // Message identity without a confirmed burn tx is rejected.
    assert!(
        BridgeTransferRecord::new(
            BridgeTransferId::parse("transfer-1").unwrap(),
            route,
            RequestId("request-1".to_string()),
            payer_for(route),
            recipient_for(route),
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            Some(evm_tx(BridgeChain::EthereumMainnet)),
            Some(message_id()),
            Some(verified_for(route, amount)),
            approve.clone(),
            step_record(BridgeWriteStep::Burn, BridgeStepState::Simulated, None),
            receive_not_started.clone(),
            Vec::new(),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    // Wrong burn transaction chain.
    let wrong_chain_burn = step_record(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(sol_tx()),
    );
    assert!(
        BridgeTransferRecord::new(
            BridgeTransferId::parse("transfer-1").unwrap(),
            route,
            RequestId("request-1".to_string()),
            payer_for(route),
            recipient_for(route),
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            BridgeTransferStatus::BurnConfirmed,
            BridgeNextStep::WaitForAttestation,
            Some(sol_tx()),
            None,
            None,
            approve.clone(),
            wrong_chain_burn,
            receive_not_started.clone(),
            Vec::new(),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    // Verified facts disagreeing with the record amount.
    assert!(
        BridgeTransferRecord::new(
            BridgeTransferId::parse("transfer-1").unwrap(),
            route,
            RequestId("request-1".to_string()),
            payer_for(route),
            recipient_for(route),
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            Some(evm_tx(BridgeChain::EthereumMainnet)),
            Some(message_id()),
            Some(verified_for(route, UsdcAmount::new(1_000_000).unwrap())),
            approve.clone(),
            burn_confirmed,
            receive_not_started.clone(),
            Vec::new(),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    // Solana source must skip approval.
    let sol_route = sol_to_arb();
    let sol_payer = payer_for(sol_route);
    let sol_recipient = recipient_for(sol_route);
    assert!(
        BridgeTransferRecord::new(
            BridgeTransferId::parse("transfer-1").unwrap(),
            sol_route,
            RequestId("request-1".to_string()),
            sol_payer,
            sol_recipient,
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            BridgeTransferStatus::Precheck,
            BridgeNextStep::Precheck,
            None,
            None,
            None,
            step_record(BridgeWriteStep::Approve, BridgeStepState::NotStarted, None),
            step_record(BridgeWriteStep::Burn, BridgeStepState::NotStarted, None),
            receive_not_started,
            Vec::new(),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );

    // Step record rules and duplicate last-known facts.
    assert!(
        BridgeStepRecord::new(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            None,
            None
        )
        .is_err()
    );
    assert!(
        BridgeStepRecord::new(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            Some(evm_tx(BridgeChain::EthereumMainnet)),
            None
        )
        .is_err()
    );
    let fact = LastKnownFact::new("key", "value", Timestamp::from_millis(TIME)).unwrap();
    assert!(LastKnownFact::new("", "value", Timestamp::from_millis(TIME)).is_err());
    assert!(LastKnownFact::new("key", "", Timestamp::from_millis(TIME)).is_err());
    assert!(LastKnownFact::new("key", "value", Timestamp::from_millis(0)).is_err());
    let duplicate = BridgeTransferRecord::new(
        BridgeTransferId::parse("transfer-1").unwrap(),
        route,
        RequestId("request-1".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Precheck,
        BridgeNextStep::Precheck,
        None,
        None,
        None,
        step_record(BridgeWriteStep::Approve, BridgeStepState::Skipped, None),
        step_record(BridgeWriteStep::Burn, BridgeStepState::NotStarted, None),
        step_record(BridgeWriteStep::Receive, BridgeStepState::NotStarted, None),
        vec![fact.clone(), fact],
        Timestamp::from_millis(TIME),
    );
    assert!(duplicate.is_err());
    assert!(serde_json::from_str::<LastKnownFact>(r#"{"key":"k","value":"v"}"#).is_err());
}

#[test]
fn preview_record_binds_step_ttl_signature_and_schema_version() {
    let route = eth_to_sol();
    for step in [
        BridgeWriteStep::Approve,
        BridgeWriteStep::Burn,
        BridgeWriteStep::Receive,
    ] {
        let preview = preview_record(route, step);
        assert_eq!(preview.step(), step);
        assert_eq!(preview.expires_at().as_millis(), TIME + 300_000);
        assert_eq!(
            preview.schema_version(),
            &FormatVersion::new(BRIDGE_PREVIEW_SCHEMA_VERSION)
        );
        let json = serde_json::to_string(&preview).unwrap();
        assert_eq!(
            serde_json::from_str::<BridgePreviewRecord>(&json).unwrap(),
            preview
        );
    }

    let preview = preview_record(route, BridgeWriteStep::Burn);
    let json = serde_json::to_string(&preview).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::Value::String("position-preview/v2".to_string());
    assert!(serde_json::from_value::<BridgePreviewRecord>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["expiresAt"] = serde_json::to_value(Timestamp::from_millis(TIME + 299_999)).unwrap();
    assert!(serde_json::from_value::<BridgePreviewRecord>(value).is_err());

    // Step/message identity and signature chain invariants.
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let recipient = recipient_for(route);
    assert!(
        BridgePreviewRecord::new(
            digest(),
            BridgeTransferId::parse("transfer-1").unwrap(),
            RequestId("request-1".to_string()),
            BridgeWriteStep::Approve,
            route,
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            recipient.clone(),
            Some(message_id()),
            b"payload".to_vec(),
            "nonce",
            Timestamp::from_millis(TIME),
            Timestamp::from_millis(TIME + 300_000),
            Revision::INITIAL,
            BridgePreviewState::Available,
        )
        .is_err()
    );
    assert!(
        BridgePreviewRecord::new(
            digest(),
            BridgeTransferId::parse("transfer-1").unwrap(),
            RequestId("request-1".to_string()),
            BridgeWriteStep::Burn,
            route,
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            recipient.clone(),
            None,
            b"payload".to_vec(),
            "nonce",
            Timestamp::from_millis(TIME),
            Timestamp::from_millis(TIME + 300_000),
            Revision::INITIAL,
            BridgePreviewState::Available,
        )
        .is_err()
    );
    let wrong_signature = BridgeSignature::new(BridgeChain::ArbitrumOne, vec![1u8; 65]).unwrap();
    assert!(
        BridgePreviewRecord::new(
            digest(),
            BridgeTransferId::parse("transfer-1").unwrap(),
            RequestId("request-1".to_string()),
            BridgeWriteStep::Receive,
            route,
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            recipient,
            Some(message_id()),
            b"payload".to_vec(),
            "nonce",
            Timestamp::from_millis(TIME),
            Timestamp::from_millis(TIME + 300_000),
            Revision::INITIAL,
            BridgePreviewState::Frozen {
                signature: wrong_signature,
                frozen_at: Timestamp::from_millis(TIME),
            },
        )
        .is_err()
    );

    assert!(BridgeSignature::new(BridgeChain::EthereumMainnet, vec![1u8; 64]).is_err());
    assert!(BridgeSignature::new(BridgeChain::SolanaMainnetBeta, vec![1u8; 65]).is_err());
    assert!(BridgeSignature::new(BridgeChain::SolanaMainnetBeta, vec![0u8; 64]).is_err());
}

#[test]
fn simulation_diagnostics_are_bounded_typed_and_roundtrip_without_old_field_change() {
    let diagnostics = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::RpcRequestError,
        Some(-32602),
        Some("invalid transaction: sanitize failed".to_string()),
        vec!["Program log: Example".to_string()],
        Some(41763),
    )
    .unwrap();
    assert_eq!(
        diagnostics.category(),
        BridgeSimulationDiagnosticCategory::RpcRequestError
    );
    assert_eq!(diagnostics.rpc_error_code(), Some(-32602));
    assert_eq!(
        diagnostics.message(),
        Some("invalid transaction: sanitize failed")
    );
    assert_eq!(diagnostics.logs().len(), 1);
    assert_eq!(diagnostics.units_consumed(), Some(41763));
    assert_eq!(
        serde_json::to_value(BridgeSimulationDiagnosticCategory::Precondition).unwrap(),
        "precondition"
    );
    assert_eq!(
        serde_json::to_value(BridgeSimulationDiagnosticCategory::ProgramRejected).unwrap(),
        "program_rejected"
    );
    for (category, text) in [
        (
            BridgeSimulationDiagnosticCategory::RpcRejected,
            "rpc_rejected",
        ),
        (
            BridgeSimulationDiagnosticCategory::HttpRejected,
            "http_rejected",
        ),
        (
            BridgeSimulationDiagnosticCategory::TransportError,
            "transport_error",
        ),
        (BridgeSimulationDiagnosticCategory::Timeout, "timeout"),
        (
            BridgeSimulationDiagnosticCategory::LocalValidation,
            "local_validation",
        ),
        (
            BridgeSimulationDiagnosticCategory::MalformedResponse,
            "malformed_response",
        ),
    ] {
        assert_eq!(serde_json::to_value(category).unwrap(), text);
    }
    let with_rpc_data = diagnostics
        .clone()
        .with_rpc_error_data("max fee per gas less than block base fee".to_string());
    assert_eq!(
        with_rpc_data.rpc_error_data(),
        Some("max fee per gas less than block base fee")
    );
    let data_json = serde_json::to_value(&with_rpc_data).unwrap();
    assert_eq!(
        data_json["rpcErrorData"],
        "max fee per gas less than block base fee"
    );
    assert_eq!(
        serde_json::from_value::<BridgeSimulationDiagnostics>(data_json).unwrap(),
        with_rpc_data
    );
    let bounded_data = diagnostics
        .clone()
        .with_rpc_error_data("x".repeat(BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS + 5));
    assert_eq!(
        bounded_data.rpc_error_data().unwrap().chars().count(),
        BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS
    );
    assert!(
        serde_json::from_value::<BridgeSimulationDiagnostics>(serde_json::json!({
            "category": "rpc_rejected",
            "rpcErrorData": "\n".to_string() + &"x".repeat(BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS)
        }))
        .is_err()
    );
    let json = serde_json::to_string(&diagnostics).unwrap();
    assert_eq!(
        serde_json::from_str::<BridgeSimulationDiagnostics>(&json).unwrap(),
        diagnostics
    );

    // Zero-valued optional fields omit serialized keys.
    let minimal = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::Other,
        None,
        None,
        Vec::new(),
        None,
    )
    .unwrap();
    let value: serde_json::Value = serde_json::to_value(&minimal).unwrap();
    assert_eq!(value["category"], "other");
    assert!(value.get("rpcErrorCode").is_none());
    assert!(value.get("rpcErrorData").is_none());
    assert!(value.get("message").is_none());
    assert!(value.get("logs").is_none());
    assert!(value.get("unitsConsumed").is_none());

    // Message/line length, count, total and control-character bounds.
    assert!(
        BridgeSimulationDiagnostics::new(
            BridgeSimulationDiagnosticCategory::Other,
            None,
            Some("x".repeat(BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS + 1)),
            Vec::new(),
            None,
        )
        .is_err()
    );
    assert!(
        BridgeSimulationDiagnostics::new(
            BridgeSimulationDiagnosticCategory::Other,
            None,
            Some("line\nbreak".to_string()),
            Vec::new(),
            None,
        )
        .is_err()
    );
    assert!(
        BridgeSimulationDiagnostics::new(
            BridgeSimulationDiagnosticCategory::Other,
            None,
            None,
            vec!["x".to_string(); BRIDGE_DIAGNOSTIC_MAX_LOGS + 1],
            None,
        )
        .is_err()
    );
    assert!(
        BridgeSimulationDiagnostics::new(
            BridgeSimulationDiagnosticCategory::Other,
            None,
            None,
            vec!["x".repeat(BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS + 1)],
            None,
        )
        .is_err()
    );
    let too_many_total_lines =
        vec!["x".repeat(BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS); BRIDGE_DIAGNOSTIC_MAX_LOGS];
    assert!(
        BridgeSimulationDiagnostics::new(
            BridgeSimulationDiagnosticCategory::Other,
            None,
            None,
            too_many_total_lines,
            None,
        )
        .is_err()
    );

    // Old report JSON without diagnostics still deserializes and re-serializes
    // without adding the optional key; attaching diagnostics is additive.
    let route = eth_to_sol();
    let report = simulated_report(route);
    let old_json = serde_json::to_value(&report).unwrap();
    assert!(old_json.get("diagnostics").is_none());
    let old_roundtrip: BridgeReport = serde_json::from_value(old_json).unwrap();
    assert_eq!(old_roundtrip, report);
    let with_diagnostics = report.with_diagnostics(Some(diagnostics));
    let value: serde_json::Value = serde_json::to_value(&with_diagnostics).unwrap();
    assert_eq!(value["diagnostics"]["category"], "rpc_request_error");
    assert_eq!(value["diagnostics"]["rpcErrorCode"], -32602);
    let decoded: BridgeReport = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.diagnostics().unwrap().units_consumed(), Some(41763));

    // Iris failure categories are additive; old diagnostics JSON without
    // httpStatus still deserializes, and new diagnostics roundtrip httpStatus.
    let old_diagnostics: serde_json::Value = serde_json::json!({
        "category": "rpc_request_error",
        "rpcErrorCode": -32602,
        "message": "old diagnostic"
    });
    let decoded_old: BridgeSimulationDiagnostics = serde_json::from_value(old_diagnostics).unwrap();
    assert_eq!(decoded_old.http_status(), None);
    assert!(
        serde_json::to_value(&decoded_old)
            .unwrap()
            .get("httpStatus")
            .is_none()
    );
    let iris_diagnostics = BridgeSimulationDiagnostics::new(
        BridgeSimulationDiagnosticCategory::IrisHttpError,
        None,
        Some("Iris HTTP 403 error code: 1010".to_string()),
        Vec::new(),
        None,
    )
    .unwrap()
    .with_http_status(403);
    assert_eq!(
        serde_json::to_value(iris_diagnostics.category()).unwrap(),
        "iris_http_error"
    );
    assert_eq!(iris_diagnostics.http_status(), Some(403));
    assert_eq!(
        serde_json::to_value(BridgeSimulationDiagnosticCategory::IrisNonJsonResponse).unwrap(),
        "iris_non_json_response"
    );
    assert_eq!(
        serde_json::to_value(BridgeSimulationDiagnosticCategory::IrisShapeMismatch).unwrap(),
        "iris_shape_mismatch"
    );
    assert_eq!(
        serde_json::to_value(BridgeSimulationDiagnosticCategory::IrisTransportError).unwrap(),
        "iris_transport_error"
    );
    let iris_json = serde_json::to_value(&iris_diagnostics).unwrap();
    assert_eq!(iris_json["httpStatus"], 403);
    assert_eq!(
        serde_json::from_value::<BridgeSimulationDiagnostics>(iris_json).unwrap(),
        iris_diagnostics
    );
}

#[test]
fn bridge_report_seals_missing_reasons_submitted_identity_and_roundtrip() {
    let route = eth_to_sol();
    let report = simulated_report(route);
    assert_eq!(
        report.schema_version(),
        &FormatVersion::new(BRIDGE_OUTPUT_SCHEMA_VERSION)
    );
    assert_eq!(report.command(), BridgeCommand::Burn);
    assert_eq!(report.step_result(), BridgeStepResult::Simulated);
    assert_eq!(report.submitted(), SubmittedState::False);
    assert_eq!(
        report.transfer_status(),
        BridgeTransferStatus::BurnSimulated
    );
    assert_eq!(report.route(), Some(route));
    assert_eq!(report.amount(), Some(UsdcAmount::new(100_000_000).unwrap()));
    assert_eq!(report.next_step(), Some(BridgeNextStep::Burn));
    assert_eq!(report.missing_reasons().len(), 4);
    assert_eq!(report.observed_at(), Timestamp::from_millis(TIME + 10));

    let json = serde_json::to_string(&report).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "bridge-output/v1");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["amount"], "100.000000");
    assert_eq!(value["mode"], "standard");
    assert!(value["sourceTx"].is_null());
    assert!(value["transferStatus"].as_str().unwrap() == "burn_simulated");
    assert_eq!(value["missingReasons"].as_array().unwrap().len(), 4);
    assert_eq!(serde_json::from_str::<BridgeReport>(&json).unwrap(), report);

    // Submitted true and unknown serialize distinctly.
    let json_false = serde_json::to_string(&SubmittedState::False).unwrap();
    assert_eq!(json_false, "\"false\"");
    assert_eq!(
        serde_json::to_string(&SubmittedState::True).unwrap(),
        "\"true\""
    );
    assert_eq!(
        serde_json::to_string(&SubmittedState::Unknown).unwrap(),
        "\"unknown\""
    );
    assert_eq!(
        serde_json::to_value(SubmittedState::Unknown).unwrap(),
        "unknown"
    );

    // Missing reasons must cover exactly the null fields.
    let base = || simulated_report(route);
    let missing_one = {
        let quote_value = quote(route, 100_000_000, 0);
        BridgeReport::new(
            BridgeCommand::Burn,
            BridgeStepResult::Simulated,
            SubmittedState::False,
            BridgeTransferStatus::BurnSimulated,
            Some(BridgeTransferId::parse("transfer-1").unwrap()),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(100_000_000).unwrap()),
            Some(quote_value),
            None,
            None,
            None,
            None,
            Some(digest()),
            Some(Timestamp::from_millis(TIME + 300_000)),
            Some(BridgeNextStep::Burn),
            None,
            Vec::new(),
            report_missing_reasons(&["sourceTx", "destinationTx", "messageId"]),
            Timestamp::from_millis(TIME),
        )
    };
    assert!(missing_one.is_err());
    let extra_reason = BridgeReport::new(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some(BridgeTransferId::parse("transfer-1").unwrap()),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote(route, 100_000_000, 0)),
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        Vec::new(),
        report_missing_reasons(&[
            "sourceTx",
            "destinationTx",
            "messageId",
            "attestation",
            "route",
        ]),
        Timestamp::from_millis(TIME),
    );
    assert!(extra_reason.is_err());
    let unknown_field_reason = BridgeReport::new(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some(BridgeTransferId::parse("transfer-1").unwrap()),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote(route, 100_000_000, 0)),
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        Vec::new(),
        report_missing_reasons(&[
            "sourceTx",
            "destinationTx",
            "messageId",
            "attestation",
            "mystery",
        ]),
        Timestamp::from_millis(TIME),
    );
    assert!(unknown_field_reason.is_err());
    let duplicate_reason = BridgeReport::new(
        BridgeCommand::Burn,
        BridgeStepResult::Simulated,
        SubmittedState::False,
        BridgeTransferStatus::BurnSimulated,
        Some(BridgeTransferId::parse("transfer-1").unwrap()),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote(route, 100_000_000, 0)),
        None,
        None,
        None,
        None,
        Some(digest()),
        Some(Timestamp::from_millis(TIME + 300_000)),
        Some(BridgeNextStep::Burn),
        None,
        Vec::new(),
        report_missing_reasons(&[
            "sourceTx",
            "sourceTx",
            "destinationTx",
            "messageId",
            "attestation",
        ]),
        Timestamp::from_millis(TIME),
    );
    assert!(duplicate_reason.is_err());
    assert!(
        base()
            .missing_reasons()
            .iter()
            .all(|entry| !entry.reason().is_empty())
    );

    // Submitted true needs a transaction; digest and expiry are paired;
    // completed needs destination tx; source tx must match route source.
    assert!(
        BridgeReport::new(
            BridgeCommand::Burn,
            BridgeStepResult::Confirmed,
            SubmittedState::True,
            BridgeTransferStatus::BurnConfirmed,
            Some(BridgeTransferId::parse("transfer-1").unwrap()),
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
            Some(BridgeNextStep::WaitForAttestation),
            None,
            Vec::new(),
            report_missing_reasons(&[
                "quote",
                "sourceTx",
                "destinationTx",
                "messageId",
                "attestation",
                "confirmationDigest",
                "expiresAt",
            ]),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    assert!(
        BridgeReport::new(
            BridgeCommand::Burn,
            BridgeStepResult::Simulated,
            SubmittedState::False,
            BridgeTransferStatus::BurnSimulated,
            Some(BridgeTransferId::parse("transfer-1").unwrap()),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(100_000_000).unwrap()),
            None,
            None,
            None,
            None,
            None,
            Some(digest()),
            None,
            Some(BridgeNextStep::Burn),
            None,
            Vec::new(),
            report_missing_reasons(&[
                "quote",
                "sourceTx",
                "destinationTx",
                "messageId",
                "attestation",
                "expiresAt",
            ]),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );
    assert!(
        BridgeReport::new(
            BridgeCommand::Burn,
            BridgeStepResult::Simulated,
            SubmittedState::False,
            BridgeTransferStatus::BurnSimulated,
            Some(BridgeTransferId::parse("transfer-1").unwrap()),
            Some(route),
            Some(BridgeMode::Standard),
            Some(UsdcAmount::new(100_000_000).unwrap()),
            None,
            Some(sol_tx()),
            None,
            None,
            None,
            None,
            None,
            Some(BridgeNextStep::Burn),
            None,
            Vec::new(),
            report_missing_reasons(&[
                "quote",
                "destinationTx",
                "messageId",
                "attestation",
                "confirmationDigest",
                "expiresAt",
            ]),
            Timestamp::from_millis(TIME),
        )
        .is_err()
    );

    // Forged JSON: wrong schema version, removed field, forged status.
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::Value::String("tx-output/v2".to_string());
    assert!(serde_json::from_value::<BridgeReport>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value.as_object_mut().unwrap().remove("route");
    assert!(serde_json::from_value::<BridgeReport>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["submitted"] = serde_json::Value::String("maybe".to_string());
    assert!(serde_json::from_value::<BridgeReport>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["missingReasons"] = serde_json::to_value(report_missing_reasons(&["sourceTx"])).unwrap();
    assert!(serde_json::from_value::<BridgeReport>(value).is_err());

    // Error shape carries code, stage, retryable and next action.
    let error = BridgeError::new(
        BridgeErrorCode::SubmitUnknown,
        BridgeStage::Submit,
        true,
        "Check the stored signature status before deciding.",
    )
    .unwrap();
    assert_eq!(error.code(), BridgeErrorCode::SubmitUnknown);
    assert_eq!(error.stage(), BridgeStage::Submit);
    assert!(error.retryable());
    assert_eq!(
        error.next_action(),
        "Check the stored signature status before deciding."
    );
    let json = serde_json::to_string(&error).unwrap();
    assert_eq!(serde_json::from_str::<BridgeError>(&json).unwrap(), error);
    assert!(
        BridgeError::new(BridgeErrorCode::InvalidInput, BridgeStage::Parse, false, "").is_err()
    );
    assert!(
        serde_json::from_str::<BridgeError>(
            r#"{"code":"invalid_input","stage":"parse","retryable":false,"nextAction":""}"#
        )
        .is_err()
    );
}

#[test]
fn step_preview_pointer_fields_history_and_backward_compatible_record_loading() {
    let first = digest();
    let second = BridgeDigest::from_bytes([0x22; 32]);
    let pointer = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Burn,
        BridgeStepState::Simulated,
        None,
        Some(second),
        Revision(1),
        Revision(4),
        vec![BridgePreviewReference::new(first, Revision::INITIAL)],
    )
    .unwrap();
    assert_eq!(pointer.current_preview_digest(), Some(second));
    assert_eq!(pointer.step_digest(), Some(second));
    assert_eq!(pointer.preview_revision(), Revision(1));
    assert_eq!(pointer.record_revision(), Revision(4));
    assert_eq!(pointer.preview_history().len(), 1);
    assert_eq!(pointer.preview_history()[0].digest(), first);
    assert_eq!(
        pointer.preview_history()[0].preview_revision(),
        Revision::INITIAL
    );
    let json = serde_json::to_string(&pointer).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(value.get("currentPreviewDigest").is_some());
    assert!(value.get("stepDigest").is_none());
    assert_eq!(value["previewRevision"], 1);
    assert_eq!(value["recordRevision"], 4);
    assert_eq!(
        serde_json::from_str::<BridgeStepRecord>(&json).unwrap(),
        pointer
    );
    // History cannot repeat the current digest or duplicate an entry.
    assert!(
        BridgeStepRecord::with_pointer(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            None,
            Some(second),
            Revision::INITIAL,
            Revision::INITIAL,
            vec![BridgePreviewReference::new(second, Revision::INITIAL)],
        )
        .is_err()
    );
    assert!(
        BridgeStepRecord::with_pointer(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            None,
            Some(second),
            Revision::INITIAL,
            Revision::INITIAL,
            vec![
                BridgePreviewReference::new(first, Revision::INITIAL),
                BridgePreviewReference::new(first, Revision::INITIAL),
            ],
        )
        .is_err()
    );
    // Legacy stored step records with `stepDigest` and without the new fields
    // still load with safe initial pointer metadata.
    let legacy = serde_json::json!({
        "step": "burn",
        "state": "simulated",
        "tx": null,
        "stepDigest": first.to_hex(),
    });
    let loaded: BridgeStepRecord = serde_json::from_value(legacy).unwrap();
    assert_eq!(loaded.current_preview_digest(), Some(first));
    assert_eq!(loaded.preview_revision(), Revision::INITIAL);
    assert_eq!(loaded.record_revision(), Revision::INITIAL);
    assert!(loaded.preview_history().is_empty());

    // Immutable preview lifecycle history states round-trip and carry no
    // signature requirements.
    for state in [
        BridgePreviewState::Superseded {
            superseded_at: Timestamp::from_millis(TIME),
        },
        BridgePreviewState::Stale {
            stale_at: Timestamp::from_millis(TIME),
        },
    ] {
        let route = eth_to_sol();
        let preview = BridgePreviewRecord::new(
            digest(),
            BridgeTransferId::parse("transfer-1").unwrap(),
            RequestId("request-1".to_string()),
            BridgeWriteStep::Burn,
            route,
            UsdcAmount::new(100_000_000).unwrap(),
            BridgeMode::Standard,
            UsdcFee::ZERO,
            recipient_for(route),
            Some(message_id()),
            b"payload".to_vec(),
            "nonce",
            Timestamp::from_millis(TIME),
            Timestamp::from_millis(TIME + 300_000),
            Revision(1),
            state,
        )
        .unwrap();
        let json = serde_json::to_string(&preview).unwrap();
        assert_eq!(
            serde_json::from_str::<BridgePreviewRecord>(&json).unwrap(),
            preview
        );
    }
    assert_valid_shape::<BridgePreviewReference>();
}
#[test]
fn bridge_data_roundtrips_frozen_output_fixture_and_rejects_missing_or_forged_fields() {
    let fixture_text = include_str!("../../../../fixtures/transactions/bridge-output.json");
    let fixture: serde_json::Value = serde_json::from_str(fixture_text).unwrap();
    let report: BridgeReport = serde_json::from_str(fixture_text).unwrap();
    assert_eq!(report.command(), BridgeCommand::Receive);
    assert_eq!(report.step_result(), BridgeStepResult::Confirmed);
    assert_eq!(report.submitted(), SubmittedState::True);
    assert_eq!(report.transfer_status(), BridgeTransferStatus::Completed);
    assert_eq!(report.next_step(), Some(BridgeNextStep::Complete));
    let encoded = serde_json::to_value(&report).unwrap();
    assert_eq!(encoded, fixture);
    assert_eq!(
        encoded["quote"]["sourceNativeFee"]["value"]["baseUnits"],
        "1000"
    );
    assert!(encoded["quote"]["sourceNativeFee"]["value"]["baseUnits"].is_string());
    assert_eq!(
        encoded["quote"]["solanaRent"]["value"]["lamports"],
        "2039280"
    );
    assert!(encoded["quote"]["solanaRent"]["value"]["lamports"].is_string());
    assert_eq!(encoded["quote"]["solanaRent"]["value"]["accountBytes"], 165);

    // Every required top-level report field must be present; only optional
    // additive diagnostics may be omitted.
    for field in [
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
    ] {
        let mut value = fixture.clone();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<BridgeReport>(value).is_err(),
            "missing {field} must be rejected"
        );
    }
    for (parent, field) in [
        ("quote", "feeBound"),
        ("quote", "sourceNativeFee"),
        ("quote", "solanaRent"),
        ("attestation", "messageId"),
    ] {
        let mut value = fixture.clone();
        value[parent].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<BridgeReport>(value).is_err(),
            "missing {parent}.{field} must be rejected"
        );
    }

    // Completed reports must carry the complete next step and a destination
    // transaction in both construction and deserialization.
    let route = eth_to_sol();
    let completed = BridgeReport::new(
        BridgeCommand::Receive,
        BridgeStepResult::Confirmed,
        SubmittedState::True,
        BridgeTransferStatus::Completed,
        Some(BridgeTransferId::parse("transfer-completed").unwrap()),
        Some(route),
        Some(BridgeMode::Standard),
        Some(UsdcAmount::new(100_000_000).unwrap()),
        Some(quote(route, 100_000_000, 0)),
        Some(evm_tx(BridgeChain::EthereumMainnet)),
        Some(sol_tx()),
        Some(message_id()),
        None,
        None,
        None,
        Some(BridgeNextStep::WaitForAttestation),
        None,
        Vec::new(),
        report_missing_reasons(&["attestation", "confirmationDigest", "expiresAt"]),
        Timestamp::from_millis(TIME + 10),
    );
    assert!(completed.is_err());
    let mut forged_completed = fixture.clone();
    forged_completed["nextStep"] = serde_json::Value::String("wait_for_attestation".to_string());
    assert!(serde_json::from_value::<BridgeReport>(forged_completed).is_err());

    // Native fee and rent integers cross the boundary as canonical decimal
    // strings; numeric, negative, padded or overflowing text is rejected.
    assert!(NativeFee::new(BridgeChain::EthereumMainnet, NativeCurrency::Eth, 1_000).is_ok());
    assert!(
        serde_json::from_str::<NativeFee>(
            r#"{"chain":"solana-mainnet-beta","currency":"eth","baseUnits":"1"}"#
        )
        .is_err()
    );
    let fee: NativeFee = serde_json::from_str(
        r#"{"chain":"solana-mainnet-beta","currency":"sol","baseUnits":"5000"}"#,
    )
    .unwrap();
    let fee_json = serde_json::to_value(fee).unwrap();
    assert_eq!(fee_json["baseUnits"], "5000");
    assert_eq!(serde_json::from_value::<NativeFee>(fee_json).unwrap(), fee);
    for bad in ["0", "-1", "+1", "01", "18446744073709551616", " 1", "1.0"] {
        assert!(
            serde_json::from_value::<NativeFee>(serde_json::json!({
                "chain": "solana-mainnet-beta",
                "currency": "sol",
                "baseUnits": bad,
            }))
            .is_err(),
            "baseUnits {bad:?} must be rejected"
        );
        assert!(
            serde_json::from_value::<SolanaRentEstimate>(serde_json::json!({
                "accountBytes": 165,
                "lamports": bad,
            }))
            .is_err(),
            "lamports {bad:?} must be rejected"
        );
    }
    let rent: SolanaRentEstimate =
        serde_json::from_value(serde_json::json!({"accountBytes": 165, "lamports": "2039280"}))
            .unwrap();
    let rent_json = serde_json::to_value(rent).unwrap();
    assert_eq!(rent_json["accountBytes"], 165);
    assert_eq!(rent_json["lamports"], "2039280");
    assert_eq!(
        serde_json::from_value::<SolanaRentEstimate>(rent_json).unwrap(),
        rent
    );

    // Diagnostic HTTP status is bounded by the frozen schema range.
    for bad in [0u16, 99, 600, u16::MAX] {
        assert!(
            serde_json::from_value::<BridgeSimulationDiagnostics>(serde_json::json!({
                "category": "iris_http_error",
                "httpStatus": bad,
            }))
            .is_err(),
            "httpStatus {bad} must be rejected"
        );
    }
    for good in [100u16, 403, 599] {
        let decoded = serde_json::from_value::<BridgeSimulationDiagnostics>(serde_json::json!({
            "category": "iris_http_error",
            "httpStatus": good,
        }))
        .unwrap();
        assert_eq!(decoded.http_status(), Some(good));
    }
}

// ---------------------------------------------------------------------------
// Migrated task-contract (I32) bridge boundary-shape test
// ---------------------------------------------------------------------------

#[test]
fn positive_bridge_task_io_matches_frozen_data_and_capability_shapes() {
    fn assert_type<T: 'static>(expected: &str) {
        assert!(
            std::any::type_name::<T>().contains(expected),
            "expected frozen bridge data shape {expected}, got {}",
            std::any::type_name::<T>()
        );
    }
    assert_type::<BridgeRoute>("BridgeRoute");
    assert_type::<UsdcAmount>("UsdcAmount");
    assert_type::<BridgeMode>("BridgeMode");
    assert_type::<ChainAccountAddress>("ChainAccountAddress");
    assert_type::<BridgeRecipient>("BridgeRecipient");
    assert_type::<ProcessResult<BridgeQuote>>("BridgeQuote");
    assert_type::<BridgeTransferRecord>("BridgeTransferRecord");
    assert_type::<ProcessResult<BridgeReport>>("BridgeReport");
    assert_type::<BridgeTransferId>("BridgeTransferId");
    assert_type::<IrisAttestation>("IrisAttestation");
    assert_type::<SignMessageRequestV2>("SignMessageRequestV2");
    assert_type::<ProcessResult<SignedMessageV2>>("SignedMessageV2");
    assert_type::<SignerRequestV2>("SignerRequestV2");
    assert_type::<ProcessResult<SignerResponseV2>>("SignerResponseV2");
    assert_type::<FrozenSignedBytes>("FrozenSignedBytes");
    assert_type::<ProcessResult<BridgeTransactionIdentity>>("BridgeTransactionIdentity");
    assert_type::<BridgePreviewRecord>("BridgePreviewRecord");
    assert_type::<SignMessageRequest>("SignMessageRequest");
    assert_type::<ProcessResult<SignedMessage>>("SignedMessage");
    assert_type::<SignedTransaction>("SignedTransaction");
    assert_type::<ProcessResult<SignatureBytes>>("SignatureBytes");
    assert_type::<PositionReport>("PositionReport");
    assert_type::<ProcessResult<RenderedOutput>>("RenderedOutput");
    assert_type::<PreviewRecord>("PreviewRecord");
    assert_type::<ConfirmationDigest>("ConfirmationDigest");
    assert_type::<UnsignedMessage>("UnsignedMessage");
    assert_eq!(BRIDGE_TRANSFER_NAMESPACE, "bridge-transfers/v1");
    assert_eq!(BRIDGE_PREVIEW_NAMESPACE, "bridge-previews/v1");
    assert_ne!(BRIDGE_TRANSFER_NAMESPACE, BRIDGE_PREVIEW_NAMESPACE);
    let _: Option<ConfirmationDigest> = None;
    let _: Option<UnsignedMessage> = None;
}
