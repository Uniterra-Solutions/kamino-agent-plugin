//! Offline fixture verification for CCTP V2 burn message decoding, field
//! binding, message-id hashing and proof/message binding.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use uniclaviger_cctp::{
    BindMessageInput, BindMessageResultClass, BindMessageTask, BurnMessageExpectation,
    CctpErrorCode, CctpProtocolTask, VerifyProofInput, VerifyProofTask,
};
use uniclaviger_data::bridge::{
    BridgeChain, BridgeRecipient, BridgeRoute, ChainAccountAddress, EvmAddress, MessageId,
    NativeUsdcAsset, SolanaUsdcRecipient, UsdcAmount,
};
use uniclaviger_data::shapes::MintId;
use uniclaviger_data::shapes::WalletAddress;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/bridge")
}

fn load_json(relative: &str) -> Value {
    let path = fixture_dir().join(relative);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let hex = text.strip_prefix("0x").expect("0x hex prefix");
    assert!(hex.len() % 2 == 0, "hex length must be even");
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn strip_0x(text: &str) -> &str {
    text.strip_prefix("0x").unwrap_or(text)
}

fn chain_from_id(id: &str) -> BridgeChain {
    match id {
        "ethereum-mainnet" => BridgeChain::EthereumMainnet,
        "arbitrum-one" => BridgeChain::ArbitrumOne,
        "solana-mainnet-beta" => BridgeChain::SolanaMainnetBeta,
        other => panic!("unknown chain id {other}"),
    }
}

fn route_from_id(id: &str) -> BridgeRoute {
    let mut parts = id.split("->");
    let source = chain_from_id(parts.next().expect("source chain"));
    let destination = chain_from_id(parts.next().expect("destination chain"));
    BridgeRoute::new(source, destination)
}

fn message_id_from_fixture(text: &str) -> MessageId {
    MessageId::parse_hex(strip_0x(text)).expect("valid fixture message hash")
}

fn fixture_messages() -> Vec<(String, Value)> {
    let fixture = load_json("messages/burn-messages.json");
    fixture["vectors"]
        .as_array()
        .expect("vectors array")
        .iter()
        .map(|vector| {
            (
                vector["id"].as_str().expect("vector id").to_string(),
                vector.clone(),
            )
        })
        .collect()
}

fn fixture_message(id: &str) -> Value {
    fixture_messages()
        .into_iter()
        .find(|(vector_id, _)| vector_id == id)
        .map(|(_, value)| value)
        .unwrap_or_else(|| panic!("missing message fixture {id}"))
}

fn solana_recipient(ata: &str) -> BridgeRecipient {
    let owner =
        WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").expect("owner");
    let mint = MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string());
    let ata = WalletAddress::parse(ata).expect("ata");
    let recipient =
        SolanaUsdcRecipient::new(owner.clone(), mint.clone(), ata, mint, owner).expect("recipient");
    BridgeRecipient::solana(recipient).expect("solana recipient")
}

fn expectation_from_expected(expected: &Value) -> BurnMessageExpectation {
    let route = route_from_id(expected["boundRouteId"].as_str().expect("route id"));
    let asset = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address = EvmAddress::parse(expected["boundAssetAddress"].as_str().unwrap())
                .expect("evm asset");
            NativeUsdcAsset::evm(route.source(), address).expect("evm native asset")
        }
        BridgeChain::SolanaMainnetBeta => {
            let mint = MintId(expected["boundAssetAddress"].as_str().unwrap().to_string());
            NativeUsdcAsset::solana(mint).expect("solana native mint")
        }
    };
    let recipient = match route.destination() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address = EvmAddress::parse(expected["boundRecipient"].as_str().unwrap())
                .expect("evm recipient");
            BridgeRecipient::evm(route.destination(), address).expect("evm recipient")
        }
        BridgeChain::SolanaMainnetBeta => {
            solana_recipient(expected["boundRecipient"].as_str().unwrap())
        }
    };
    let amount = UsdcAmount::new(
        expected["boundAmountBaseUnits"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap(),
    )
    .expect("checked amount");
    let payer = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address =
                EvmAddress::parse(expected["boundPayer"].as_str().unwrap()).expect("evm payer");
            ChainAccountAddress::evm(route.source(), address).expect("payer")
        }
        BridgeChain::SolanaMainnetBeta => ChainAccountAddress::solana(
            WalletAddress::parse(expected["boundPayer"].as_str().unwrap()).unwrap(),
        ),
    };
    BurnMessageExpectation {
        route,
        asset,
        amount,
        recipient,
        expected_message_id: None,
        expected_payer: Some(payer),
    }
}

fn address_string(address: &uniclaviger_data::bridge::ChainAddress) -> String {
    match address {
        uniclaviger_data::bridge::ChainAddress::Evm(address) => address.as_str().to_string(),
        uniclaviger_data::bridge::ChainAddress::Solana(address) => address.as_str().to_string(),
    }
}

fn recipient_string(recipient: &BridgeRecipient) -> String {
    match recipient.address() {
        uniclaviger_data::bridge::BridgeRecipientAddress::Evm(address) => {
            address.as_str().to_string()
        }
        uniclaviger_data::bridge::BridgeRecipientAddress::Solana(recipient) => {
            recipient.ata().as_str().to_string()
        }
    }
}

fn expected_address_default(chain: BridgeChain, text: &str) -> String {
    match chain {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => EvmAddress::parse(text)
            .expect("evm address")
            .as_str()
            .to_string(),
        BridgeChain::SolanaMainnetBeta => WalletAddress::parse(text)
            .expect("solana address")
            .as_str()
            .to_string(),
    }
}

#[test]
fn burn_message_vectors_decode_bind_and_reject_every_malicious_mutation() {
    let task = BindMessageTask::new();
    let mut valid_seen = 0;
    let mut reject_seen = 0;
    for (id, vector) in fixture_messages() {
        let value = &vector["value"];
        let raw = hex_bytes(value["rawHex"].as_str().expect("rawHex"));
        let expected = &value["expected"];
        let disposition = expected["disposition"].as_str().expect("disposition");
        let mut expectation = expectation_from_expected(expected);
        if disposition == "accept" {
            valid_seen += 1;
            let expected_hash = message_id_from_fixture(
                value["messageHashKeccak256"]
                    .as_str()
                    .expect("message hash"),
            );
            expectation.expected_message_id = Some(expected_hash);
            let outcome = task.run(BindMessageInput::Bound {
                raw_message: &raw,
                expectation: &expectation,
                source_template: None,
            });
            assert_eq!(
                outcome.result_class,
                BindMessageResultClass::Accepted,
                "{id}: expected accept, got {:?}",
                outcome.error_code
            );
            let message = outcome.message.expect("decoded message");
            assert_eq!(message.message_id, expected_hash, "{id}: message id");
            assert_eq!(
                message.route.source_domain().get() as u64,
                expected["boundSourceDomain"].as_u64().unwrap(),
                "{id}: source domain"
            );
            assert_eq!(
                message.route.destination_domain().get() as u64,
                expected["boundDestinationDomain"].as_u64().unwrap(),
                "{id}: destination domain"
            );
            assert_eq!(
                address_string(message.asset.address()),
                expected_address_default(
                    expectation.route.source(),
                    expected["boundAssetAddress"].as_str().unwrap()
                ),
                "{id}: bound asset"
            );
            assert_eq!(
                recipient_string(&message.recipient),
                expected_address_default(
                    expectation.route.destination(),
                    expected["boundRecipient"].as_str().unwrap()
                ),
                "{id}: bound recipient"
            );
            assert_eq!(
                address_string(message.payer.address()),
                expected_address_default(
                    expectation.route.source(),
                    expected["boundPayer"].as_str().unwrap()
                ),
                "{id}: bound payer"
            );
            assert_eq!(
                message.amount.base_units().to_string(),
                expected["boundAmountBaseUnits"].as_str().unwrap(),
                "{id}: bound amount"
            );
            assert_eq!(
                message.max_fee.base_units().to_string(),
                expected["boundFeeBoundBaseUnits"].as_str().unwrap(),
                "{id}: max fee bound"
            );
            assert_eq!(
                message.fee_executed.base_units().to_string(),
                expected["boundFeeExecutedBaseUnits"].as_str().unwrap(),
                "{id}: fee executed"
            );
            assert_eq!(
                message.expiration_block.to_string(),
                expected["expirationBlock"].as_str().unwrap(),
                "{id}: expiration block"
            );
            assert_eq!(
                message.mode_result.requested_mode.as_str(),
                expected["boundMode"].as_str().unwrap(),
                "{id}: requested mode"
            );
            assert_eq!(
                message.mode_result.actual_mode.as_str(),
                expected["boundMode"].as_str().unwrap(),
                "{id}: actual mode"
            );
            assert!(!message.mode_result.mode_mismatch);
            assert!(!message.mode_result.re_burn_allowed);
            assert!(!message.mode_result.extra_fee_charged);
        } else {
            reject_seen += 1;
            expectation.expected_message_id = Some(message_id_from_fixture(
                value["messageHashKeccak256"].as_str().unwrap(),
            ));
            let outcome = task.run(BindMessageInput::Bound {
                raw_message: &raw,
                expectation: &expectation,
                source_template: None,
            });
            assert_eq!(
                outcome.result_class,
                BindMessageResultClass::Rejected,
                "{id}: expected reject"
            );
            assert_eq!(
                outcome.error_code.map(CctpErrorCode::as_str),
                Some(expected["reasonCode"].as_str().unwrap()),
                "{id}: reject reason"
            );
            assert!(
                outcome.message.is_none(),
                "{id}: reject must not return message"
            );
        }
    }
    assert_eq!(valid_seen, 8, "four routes x standard/fast valid messages");
    assert_eq!(reject_seen, 11, "all malicious message mutations covered");
}

#[test]
fn message_id_binding_rejects_substituted_message_and_wrong_payer() {
    let task = BindMessageTask::new();
    let standard = fixture_message("message.valid.ethereum-mainnet->solana-mainnet-beta.standard");
    let fast = fixture_message("message.valid.ethereum-mainnet->solana-mainnet-beta.fast");
    let standard_raw = hex_bytes(standard["value"]["rawHex"].as_str().unwrap());
    let fast_raw = hex_bytes(fast["value"]["rawHex"].as_str().unwrap());
    let fast_id = message_id_from_fixture(fast["value"]["messageHashKeccak256"].as_str().unwrap());
    let standard_id =
        message_id_from_fixture(standard["value"]["messageHashKeccak256"].as_str().unwrap());
    let mut expectation = expectation_from_expected(&standard["value"]["expected"]);
    expectation.expected_message_id = Some(fast_id);
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: &standard_raw,
        expectation: &expectation,
        source_template: None,
    });
    assert_eq!(outcome.result_class, BindMessageResultClass::Rejected);
    assert_eq!(outcome.error_code, Some(CctpErrorCode::MessageMismatch));

    let mut expectation = expectation_from_expected(&standard["value"]["expected"]);
    expectation.expected_message_id = Some(standard_id);
    expectation.expected_payer = Some(
        ChainAccountAddress::evm(
            BridgeChain::EthereumMainnet,
            EvmAddress::parse("0x2222222222222222222222222222222222222222").unwrap(),
        )
        .unwrap(),
    );
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: &standard_raw,
        expectation: &expectation,
        source_template: None,
    });
    assert_eq!(outcome.error_code, Some(CctpErrorCode::UnexpectedSender));

    let truncated = &standard_raw[..standard_raw.len() - 1];
    let mut expectation = expectation_from_expected(&standard["value"]["expected"]);
    expectation.expected_message_id = None;
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: truncated,
        expectation: &expectation,
        source_template: None,
    });
    assert_eq!(outcome.error_code, Some(CctpErrorCode::InvalidLength));

    let mut with_hook = fast_raw.clone();
    with_hook.extend_from_slice(&[0xde, 0xad]);
    let mut expectation = expectation_from_expected(&fast["value"]["expected"]);
    expectation.expected_message_id = None;
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: &with_hook,
        expectation: &expectation,
        source_template: None,
    });
    assert_eq!(outcome.error_code, Some(CctpErrorCode::UnsupportedHookData));
}

#[test]
fn proof_binding_rejects_other_transfer_proof_and_invalid_length() {
    let task = VerifyProofTask::new();
    let fixture = load_json("proofs/proofs.json");
    let messages: std::collections::BTreeMap<String, (Vec<u8>, MessageId)> = fixture_messages()
        .into_iter()
        .map(|(id, vector)| {
            let raw = hex_bytes(vector["value"]["rawHex"].as_str().unwrap());
            let message_id =
                message_id_from_fixture(vector["value"]["messageHashKeccak256"].as_str().unwrap());
            (id, (raw, message_id))
        })
        .collect();
    let mut checked = 0;
    for vector in fixture["vectors"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let value = &vector["value"];
        let case_kind = value["caseKind"].as_str().unwrap();
        let claimed_id = value["messageVectorId"].as_str().unwrap();
        let signed_id = value["signedMessageVectorId"].as_str().unwrap();
        let claimed = messages.get(claimed_id).expect("claimed message");
        let signed = messages.get(signed_id).expect("signed message");
        let proof = hex_bytes(value["attestation"]["attestationHex"].as_str().unwrap());
        match case_kind {
            "valid" => {
                let outcome = task.run(VerifyProofInput {
                    raw_message: &claimed.0,
                    expected_message_id: claimed.1,
                    attestation: &proof,
                });
                assert!(outcome.accepted, "{id}: valid proof must bind");
                assert_eq!(outcome.proof.as_deref(), Some(proof.as_slice()));
                assert_eq!(outcome.message_id, claimed.1);
                checked += 1;
            }
            "substituted_other_transfer" => {
                let outcome = task.run(VerifyProofInput {
                    raw_message: &signed.0,
                    expected_message_id: claimed.1,
                    attestation: &proof,
                });
                assert!(!outcome.accepted, "{id}: substituted proof must reject");
                assert_eq!(
                    outcome.error_code,
                    Some(CctpErrorCode::ProofForDifferentTransfer)
                );
                checked += 1;
            }
            "invalid_attestation_length" => {
                let outcome = task.run(VerifyProofInput {
                    raw_message: &claimed.0,
                    expected_message_id: claimed.1,
                    attestation: &proof,
                });
                assert!(!outcome.accepted, "{id}: invalid length must reject");
                assert_eq!(
                    outcome.error_code,
                    Some(CctpErrorCode::InvalidAttestationLength)
                );
                checked += 1;
            }
            _ => {}
        }
    }
    assert!(
        checked >= 7,
        "valid, substituted and invalid-length proofs checked"
    );
}

#[test]
fn native_usdc_constants_are_exact() {
    let task = CctpProtocolTask::new();
    let eth = task.native_usdc(BridgeChain::EthereumMainnet);
    assert_eq!(
        address_string(eth.address()),
        "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48"
    );
    let arb = task.native_usdc(BridgeChain::ArbitrumOne);
    assert_eq!(
        address_string(arb.address()),
        "0xaf88d065e77c8cc2239327c5edb3a432268e5831"
    );
    let sol = task.native_usdc(BridgeChain::SolanaMainnetBeta);
    assert_eq!(
        address_string(sol.address()),
        "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
    );
}

#[test]
fn bind_message_template_check_relaxes_only_zero_placeholder_nonce_and_finality() {
    let task = BindMessageTask::new();
    let standard = fixture_message("message.valid.ethereum-mainnet->solana-mainnet-beta.standard");
    let message = hex_bytes(standard["value"]["rawHex"].as_str().unwrap());
    let message_id =
        message_id_from_fixture(standard["value"]["messageHashKeccak256"].as_str().unwrap());
    let mut expectation = expectation_from_expected(&standard["value"]["expected"]);
    expectation.expected_message_id = Some(message_id);
    let mut placeholder = message.clone();
    placeholder[12..44].fill(0);
    placeholder[144..148].fill(0);
    for template in [message.as_slice(), placeholder.as_slice()] {
        let outcome = task.run(BindMessageInput::Bound {
            raw_message: &message,
            expectation: &expectation,
            source_template: Some(template),
        });
        assert_eq!(outcome.result_class, BindMessageResultClass::Accepted);
        assert_eq!(
            outcome.message.expect("bound message").message_id,
            message_id
        );
    }
    let mut mismatched = placeholder.clone();
    mismatched[148] ^= 0x01;
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: &message,
        expectation: &expectation,
        source_template: Some(&mismatched),
    });
    assert_eq!(outcome.result_class, BindMessageResultClass::Rejected);
    assert_eq!(outcome.error_code, Some(CctpErrorCode::MessageMismatch));
    let mut non_placeholder_nonce = placeholder.clone();
    non_placeholder_nonce[12] = 1;
    let outcome = task.run(BindMessageInput::Bound {
        raw_message: &message,
        expectation: &expectation,
        source_template: Some(&non_placeholder_nonce),
    });
    assert_eq!(outcome.result_class, BindMessageResultClass::Rejected);
    assert_eq!(outcome.error_code, Some(CctpErrorCode::MessageMismatch));
}
