//! Contract tests for the versioned signer protocol data: frozen v1
//! Ed25519/Solana-only wire vectors, v2 EVM ECDSA and per-slot identity,
//! capability, chain and expected-identity binding, fixed fixtures and
//! fail-closed deserialization.

use serde_json::{Value, json};
use uniclaviger_data::bridge::BridgeWriteStep;
use uniclaviger_data::shapes::{Network, RequestId};
use uniclaviger_data::signer::*;
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, WriteErrorCode,
};

const FIXTURE: &str = include_str!("../../../../fixtures/transactions/signer-protocol-v2.json");
const SOLANA_PUBLIC_KEY: &str = "LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY";
const SOLANA_SIGNATURE: &str =
    "7z8GcFcMNwCGuiNX7AzpkXrzhnqenSpYoA6hdHqfmbKSezHczNJCuakboR7M9FVPVsC9XxpKe8W99CuWRMYdMH7";
const EVM_PUBLIC_KEY: &str = "0x12121212121212121212121212121212121212121212121212121212121212123434343434343434343434343434343434343434343434343434343434343434";
const EVM_ADDRESS: &str = "0xabababababababababababababababababababab";
const EVM_SIGNATURE: &str = "0x111111111111111111111111111111111111111111111111111111111111111122222222222222222222222222222222222222222222222222222222222222221b";
const DIGEST_SOLANA: &str = "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b";
const DIGEST_EVM: &str = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a";

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn solana_key() -> SignerPublicKey {
    SignerPublicKey::parse(SOLANA_PUBLIC_KEY).unwrap()
}

fn evm_key() -> EvmPublicKey {
    EvmPublicKey::parse(EVM_PUBLIC_KEY).unwrap()
}

fn evm_address() -> EvmAddress {
    EvmAddress::parse(EVM_ADDRESS).unwrap()
}

fn evm_signature() -> EvmSignature {
    EvmSignature::parse_hex(EVM_SIGNATURE).unwrap()
}

fn solana_identity() -> SignerSlotPublicIdentity {
    SignerSlotPublicIdentity::solana_ed25519(solana_key())
}

fn evm_identity() -> SignerSlotPublicIdentity {
    SignerSlotPublicIdentity::evm_ecdsa(evm_key(), evm_address())
}

fn digest(hex: &str) -> MessageDigest {
    MessageDigest::parse_hex(hex).unwrap()
}

fn v1_identity_from(value: &Value) -> SignerIdentity {
    serde_json::from_value(value.clone()).unwrap()
}

fn v2_identity_from(value: &Value) -> SignerIdentityV2 {
    serde_json::from_value(value.clone()).unwrap()
}

fn v2_request_from(value: &Value) -> SignMessageRequestV2 {
    serde_json::from_value(value.clone()).unwrap()
}

fn v2_signed_from(value: &Value) -> SignedMessageV2 {
    serde_json::from_value(value.clone()).unwrap()
}

fn assert_no_secret_fields(value: &Value) {
    let text = serde_json::to_string(value).unwrap().to_ascii_lowercase();
    for forbidden in [
        "private",
        "passphrase",
        "password",
        "key_path",
        "seed",
        "secret",
        "mnemonic",
    ] {
        assert!(
            !text.contains(forbidden),
            "signer public data must not contain {forbidden}: {text}"
        );
    }
}

#[test]
fn protocol_constants_and_v1_wire_contract_are_frozen() {
    let fixture = fixture();
    assert_eq!(
        SIGNER_PROTOCOL_VERSION,
        fixture["protocolVersions"]["v1"].as_u64().unwrap() as u16
    );
    assert_eq!(
        SIGNER_PROTOCOL_VERSION_V2,
        fixture["protocolVersions"]["v2"].as_u64().unwrap() as u16
    );
    assert_eq!(SIGNER_PROTOCOL_VERSION, 1);
    assert_eq!(SIGNER_PROTOCOL_VERSION_V2, 2);
    assert_eq!(fixture["secretMaterial"], json!(false));

    // Old v1 identity/request/reply constructors and wire shapes are unchanged.
    let identity_value = &fixture["v1"]["identity"];
    let identity = v1_identity_from(identity_value);
    assert_eq!(identity.protocol_version(), 1);
    assert_eq!(identity.scheme(), SignatureScheme::Ed25519);
    assert_eq!(identity.signer_public_key(), &solana_key());
    assert_eq!(identity.provider(), SignerProvider::OpenSsl);
    assert_eq!(identity.state(), SignerState::Unlocked);
    assert_eq!(serde_json::to_value(&identity).unwrap(), *identity_value);
    assert_eq!(
        SignerIdentity::new(
            SIGNER_PROTOCOL_VERSION,
            SignatureScheme::Ed25519,
            solana_key(),
            vec![Network::MainnetBeta],
            SignerProvider::OpenSsl,
            SignerState::Unlocked,
        )
        .unwrap(),
        identity
    );

    let request_value = &fixture["v1"]["signMessageRequest"];
    let request: SignMessageRequest = serde_json::from_value(request_value.clone()).unwrap();
    assert_eq!(request.request_id().0, "req-v2-solana");
    assert_eq!(request.message_bytes(), &[1, 2, 3, 4]);
    assert_eq!(request.message_digest(), digest(DIGEST_SOLANA));
    assert_eq!(request.network(), Network::MainnetBeta);
    assert_eq!(request.context(), "bridge-burn");
    assert_eq!(serde_json::to_value(&request).unwrap(), *request_value);
    assert_eq!(
        SignMessageRequest::new(
            request.request_id().clone(),
            vec![1, 2, 3, 4],
            digest(DIGEST_SOLANA),
            Network::MainnetBeta,
            "bridge-burn",
        )
        .unwrap(),
        request
    );
    assert!(
        SignMessageRequest::new(
            request.request_id().clone(),
            request.message_bytes().to_vec(),
            request.message_digest(),
            Network::Devnet,
            "x",
        )
        .is_err()
    );

    let signed_value = &fixture["v1"]["signedMessage"];
    let signed: SignedMessage = serde_json::from_value(signed_value.clone()).unwrap();
    assert_eq!(signed.request_id().0, "req-v2-solana");
    assert_eq!(signed.signature().bytes().len(), 64);
    assert_eq!(signed.signer_public_key(), &solana_key());
    assert_eq!(serde_json::to_value(&signed).unwrap(), *signed_value);
    assert_eq!(
        SignedMessage::new(
            signed.request_id().clone(),
            SignatureBytes::parse_base58(SOLANA_SIGNATURE).unwrap(),
            solana_key(),
        )
        .unwrap(),
        signed
    );

    let request_enum = SignerRequest::SignMessage(request.clone());
    let response_enum = SignerResponse::Signed(signed.clone());
    assert_eq!(
        serde_json::from_str::<SignerRequest>(&serde_json::to_string(&request_enum).unwrap())
            .unwrap(),
        request_enum
    );
    assert_eq!(
        serde_json::from_str::<SignerResponse>(&serde_json::to_string(&response_enum).unwrap())
            .unwrap(),
        response_enum
    );
    assert_eq!(
        serde_json::to_value(SignerResponse::Error(WriteErrorCode::SignerLocked)).unwrap(),
        json!({"error": "signer_locked"})
    );
    assert_eq!(SignatureScheme::Ed25519.as_str(), "ed25519");
    assert_eq!(
        serde_json::to_value(SignatureScheme::Ed25519).unwrap(),
        json!("ed25519")
    );

    // The v1 scheme variant is preserved; the new EVM scheme has its own tag.
    assert_eq!(SignatureScheme::EvmEcdsa.as_str(), "evm_ecdsa");
    assert_eq!(
        serde_json::to_value(SignatureScheme::EvmEcdsa).unwrap(),
        json!("evm_ecdsa")
    );

    // The v1 identity contract stays Ed25519/Solana-only on construction and
    // deserialization.
    assert!(
        SignerIdentity::new(
            SIGNER_PROTOCOL_VERSION,
            SignatureScheme::EvmEcdsa,
            solana_key(),
            vec![Network::MainnetBeta],
            SignerProvider::OpenSsl,
            SignerState::Locked,
        )
        .is_err()
    );
    let invalid_v1 = fixture["v2"]["invalid"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "v1_identity_evm_scheme")
        .unwrap();
    assert!(serde_json::from_value::<SignerIdentity>(invalid_v1["value"].clone()).is_err());

    // v1 deserialization goes through the same constructors and rejects
    // unknown secret fields on every CLI-facing shape.
    let mut v1_identity_secret = identity_value.clone();
    v1_identity_secret["private_key"] = json!("must-not-be-accepted");
    assert!(serde_json::from_value::<SignerIdentity>(v1_identity_secret).is_err());
    let mut v1_request_secret = request_value.clone();
    v1_request_secret["passphrase"] = json!("must-not-be-accepted");
    assert!(serde_json::from_value::<SignMessageRequest>(v1_request_secret).is_err());
    let mut v1_signed_secret = signed_value.clone();
    v1_signed_secret["key_path"] = json!("must-not-be-accepted");
    assert!(serde_json::from_value::<SignedMessage>(v1_signed_secret).is_err());

    // SignedMessage deserialization also runs the completeness constructor.
    let mut empty_id_signed = signed_value.clone();
    empty_id_signed["request_id"] = json!("");
    assert!(serde_json::from_value::<SignedMessage>(empty_id_signed).is_err());
}

#[test]
fn evm_shapes_are_distinct_validated_and_secret_free() {
    let address = evm_address();
    assert_eq!(address.bytes(), [0xab; 20]);
    assert_eq!(address.as_str(), EVM_ADDRESS);
    assert_eq!(address.to_string(), EVM_ADDRESS);
    assert_eq!(
        serde_json::from_str::<EvmAddress>(&format!("\"{EVM_ADDRESS}\"")).unwrap(),
        address
    );
    assert!(EvmAddress::from_bytes([0u8; 20]).is_err());
    assert!(EvmAddress::parse("0x0000000000000000000000000000000000000000").is_err());
    assert!(EvmAddress::parse("0xABABABABABABABABABABABABABABABABABABABAB").is_err());
    assert!(EvmAddress::parse("abababababababababababababababababababab").is_err());
    assert!(EvmAddress::parse("0xabab").is_err());
    assert!(EvmAddress::parse("").is_err());

    let public_key = evm_key();
    assert_eq!(public_key.bytes().len(), 64);
    assert_eq!(public_key.as_str(), EVM_PUBLIC_KEY);
    let mut zero_key_bytes = [0u8; 64];
    zero_key_bytes[..32].copy_from_slice(&[1u8; 32]);
    zero_key_bytes[32..].copy_from_slice(&[2u8; 32]);
    assert!(EvmPublicKey::from_bytes(zero_key_bytes).is_ok());
    assert!(EvmPublicKey::from_bytes([0u8; 64]).is_err());
    assert!(EvmPublicKey::parse(EVM_PUBLIC_KEY).is_ok());
    assert!(EvmPublicKey::parse(&EVM_PUBLIC_KEY.replace("12", "AB")).is_err());
    // 65-byte uncompressed key with 0x04 prefix is not the data shape.
    assert!(
        EvmPublicKey::parse(&format!(
            "0x04{}",
            &EVM_PUBLIC_KEY.strip_prefix("0x").unwrap()
        ))
        .is_err()
    );

    let signature = evm_signature();
    assert_eq!(signature.bytes().len(), 65);
    assert_eq!(signature.r(), [0x11u8; 32]);
    assert_eq!(signature.s(), [0x22u8; 32]);
    assert_eq!(signature.v(), 27);
    assert_eq!(signature.as_str(), EVM_SIGNATURE);
    assert_eq!(signature.to_hex(), EVM_SIGNATURE);
    assert_eq!(
        EvmSignature::new([0x11; 32], [0x22; 32], 27).unwrap(),
        signature
    );
    assert_eq!(
        serde_json::from_str::<EvmSignature>(&format!("\"{EVM_SIGNATURE}\"")).unwrap(),
        signature
    );
    assert!(EvmSignature::new([0u8; 32], [0x22; 32], 27).is_err());
    assert!(EvmSignature::new([0x11; 32], [0u8; 32], 27).is_err());
    assert!(EvmSignature::new([0x11; 32], [0x22; 32], 26).is_err());
    assert!(EvmSignature::new([0x11; 32], [0x22; 32], 0).is_err());
    assert!(EvmSignature::new([0x11; 32], [0x22; 32], 1).is_err());
    assert!(EvmSignature::new([0x11; 32], [0x22; 32], 29).is_err());
    assert!(EvmSignature::parse_hex(&EVM_SIGNATURE.replace("1b", "1c")).is_ok());
    assert!(EvmSignature::parse_hex(&EVM_SIGNATURE.to_uppercase()).is_err());
    assert!(EvmSignature::parse_hex("0x1111").is_err());

    // EVM public shapes serialize as canonical strings and have no secret field.
    assert_eq!(serde_json::to_value(&address).unwrap(), json!(EVM_ADDRESS));
    assert_eq!(
        serde_json::to_value(&public_key).unwrap(),
        json!(EVM_PUBLIC_KEY)
    );
    assert_eq!(
        serde_json::to_value(&signature).unwrap(),
        json!(EVM_SIGNATURE)
    );
    assert_no_secret_fields(&json!({
        "public_key": public_key,
        "address": address,
        "signature": signature,
    }));
}

#[test]
fn chain_slot_capability_and_identity_binding_rules() {
    assert_eq!(SignerChain::EthereumMainnet.as_str(), "ethereum_mainnet");
    assert_eq!(SignerChain::ArbitrumOne.as_str(), "arbitrum_one");
    assert_eq!(
        SignerChain::SolanaMainnetBeta.as_str(),
        "solana_mainnet_beta"
    );
    assert_eq!(SignerChain::EthereumMainnet.chain_id(), Some(1));
    assert_eq!(SignerChain::ArbitrumOne.chain_id(), Some(42_161));
    assert_eq!(SignerChain::SolanaMainnetBeta.chain_id(), None);
    assert_eq!(
        SignerChain::from_network(Network::MainnetBeta),
        Some(SignerChain::SolanaMainnetBeta)
    );
    assert_eq!(SignerChain::from_network(Network::Devnet), None);
    assert_eq!(SignerChain::from_network(Network::Testnet), None);
    assert_eq!(
        SignerChain::EthereumMainnet.key_slot(),
        SignerKeySlot::EvmEcdsa
    );
    assert_eq!(SignerChain::ArbitrumOne.scheme(), SignatureScheme::EvmEcdsa);
    assert_eq!(
        SignerChain::SolanaMainnetBeta.key_slot(),
        SignerKeySlot::SolanaEd25519
    );

    assert_eq!(SignerKeySlot::SolanaEd25519.as_str(), "solana_ed25519");
    assert_eq!(SignerKeySlot::EvmEcdsa.as_str(), "evm_ecdsa");
    assert_eq!(
        SignerKeySlot::SolanaEd25519.scheme(),
        SignatureScheme::Ed25519
    );
    assert_eq!(SignerKeySlot::EvmEcdsa.scheme(), SignatureScheme::EvmEcdsa);
    assert_eq!(
        SignerKeySlot::SolanaEd25519.capability(),
        SignerCapability::SolanaEd25519
    );
    assert_eq!(
        SignerKeySlot::EvmEcdsa.capability(),
        SignerCapability::EvmEcdsa
    );

    assert_eq!(
        SignerCapability::SolanaEd25519.chains(),
        &[SignerChain::SolanaMainnetBeta]
    );
    assert_eq!(
        SignerCapability::EvmEcdsa.chains(),
        &[SignerChain::EthereumMainnet, SignerChain::ArbitrumOne]
    );
    assert!(SignerCapability::EvmEcdsa.supports_chain(SignerChain::EthereumMainnet));
    assert!(SignerCapability::EvmEcdsa.supports_chain(SignerChain::ArbitrumOne));
    assert!(!SignerCapability::EvmEcdsa.supports_chain(SignerChain::SolanaMainnetBeta));
    assert!(!SignerCapability::SolanaEd25519.supports_chain(SignerChain::EthereumMainnet));

    assert_eq!(solana_identity().slot(), SignerKeySlot::SolanaEd25519);
    assert_eq!(solana_identity().scheme(), SignatureScheme::Ed25519);
    assert_eq!(solana_identity().solana_public_key(), Some(&solana_key()));
    assert_eq!(solana_identity().evm_public_key(), None);
    assert_eq!(solana_identity().evm_address(), None);
    assert_eq!(evm_identity().slot(), SignerKeySlot::EvmEcdsa);
    assert_eq!(evm_identity().scheme(), SignatureScheme::EvmEcdsa);
    assert_eq!(evm_identity().evm_public_key(), Some(&evm_key()));
    assert_eq!(evm_identity().evm_address(), Some(&evm_address()));
    assert_eq!(evm_identity().solana_public_key(), None);

    let fixture = fixture();
    let identities = &fixture["v2"]["identities"];
    let single_solana = v2_identity_from(&identities["singleSolanaSlot"]);
    assert_eq!(
        single_solana,
        SignerIdentityV2::single_solana_slot(
            solana_key(),
            SignerProvider::OpenSsl,
            SignerState::Unlocked,
        )
    );
    let single_evm = v2_identity_from(&identities["singleEvmSlotUnlocked"]);
    assert_eq!(
        single_evm,
        SignerIdentityV2::single_evm_slot(
            evm_key(),
            evm_address(),
            SignerProvider::OpenSsl,
            SignerState::Unlocked,
        )
    );
    let dual = v2_identity_from(&identities["dualSlotSolanaUnlockedEvmLocked"]);
    assert_eq!(dual.slots().len(), 2);
    assert_eq!(
        dual.slot(SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    assert_eq!(
        dual.slot(SignerKeySlot::EvmEcdsa).unwrap().unlock_state(),
        SignerState::Locked
    );
    for (name, value) in identities.as_object().unwrap() {
        let parsed: SignerIdentityV2 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            *value,
            "identity fixture {name} must roundtrip"
        );
        assert_no_secret_fields(value);
    }
    assert_eq!(
        serde_json::to_value(&dual).unwrap(),
        identities["dualSlotSolanaUnlockedEvmLocked"]
    );

    // Every redundant binding field is validated on construction.
    assert_eq!(
        SignerSlotIdentity::new(
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::EvmEcdsa,
            SignerCapability::SolanaEd25519,
            vec![SignerChain::SolanaMainnetBeta],
            solana_identity(),
            SignerState::Unlocked,
        )
        .unwrap_err(),
        SignerProtocolError::SchemeMismatch
    );
    assert_eq!(
        SignerSlotIdentity::new(
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::EvmEcdsa,
            vec![SignerChain::SolanaMainnetBeta],
            solana_identity(),
            SignerState::Unlocked,
        )
        .unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );
    assert_eq!(
        SignerSlotIdentity::new(
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            vec![SignerChain::EthereumMainnet],
            solana_identity(),
            SignerState::Unlocked,
        )
        .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        SignerSlotIdentity::new(
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            vec![
                SignerChain::SolanaMainnetBeta,
                SignerChain::SolanaMainnetBeta
            ],
            solana_identity(),
            SignerState::Unlocked,
        )
        .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        SignerSlotIdentity::new(
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            Vec::new(),
            evm_identity(),
            SignerState::Unlocked,
        )
        .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        SignerIdentityV2::new(1, SignerProvider::OpenSsl, single_solana.slots().to_vec())
            .unwrap_err(),
        SignerProtocolError::UnsupportedProtocolVersion
    );
    assert_eq!(
        SignerIdentityV2::new(2, SignerProvider::OpenSsl, Vec::new()).unwrap_err(),
        SignerProtocolError::InvalidRequest
    );
    assert_eq!(
        SignerIdentityV2::new(
            2,
            SignerProvider::OpenSsl,
            vec![
                single_solana.slots()[0].clone(),
                single_solana.slots()[0].clone()
            ]
        )
        .unwrap_err(),
        SignerProtocolError::SlotMismatch
    );
}

#[test]
fn v2_requests_bind_scheme_chain_slot_expected_identity_digest_and_capability() {
    let fixture = fixture();
    let requests = &fixture["v2"]["requests"];
    let solana_request = v2_request_from(&requests["signMessageSolana"]);
    let eth_request = v2_request_from(&requests["signMessageEvmEthereum"]);
    let arb_request = v2_request_from(&requests["signMessageEvmArbitrum"]);
    for (name, value) in requests.as_object().unwrap() {
        if !name.starts_with("signMessage") {
            continue;
        }
        let parsed = v2_request_from(value);
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            *value,
            "request fixture {name} must roundtrip"
        );
        assert_no_secret_fields(value);
    }
    assert_eq!(
        solana_request,
        SignMessageRequestV2::new(
            2,
            RequestId("req-v2-solana".to_string()),
            vec![1, 2, 3, 4],
            digest(DIGEST_SOLANA),
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            solana_identity(),
            "bridge-burn",
        )
        .unwrap()
    );
    assert_eq!(
        eth_request,
        SignMessageRequestV2::new(
            2,
            RequestId("req-v2-evm-eth".to_string()),
            vec![222, 173, 190, 239],
            digest(DIGEST_EVM),
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "bridge-approve",
        )
        .unwrap()
    );
    assert_eq!(solana_request.scheme(), SignatureScheme::Ed25519);
    assert_eq!(solana_request.slot(), SignerKeySlot::SolanaEd25519);
    assert_eq!(solana_request.chain(), SignerChain::SolanaMainnetBeta);
    assert_eq!(solana_request.capability(), SignerCapability::SolanaEd25519);
    assert_eq!(solana_request.message_digest(), digest(DIGEST_SOLANA));
    assert_eq!(
        solana_request.expected_public_identity(),
        &solana_identity()
    );
    assert_eq!(eth_request.scheme(), SignatureScheme::EvmEcdsa);
    assert_eq!(eth_request.chain(), SignerChain::EthereumMainnet);
    assert_eq!(arb_request.chain(), SignerChain::ArbitrumOne);

    let identities = &fixture["v2"]["identities"];
    let single_solana = v2_identity_from(&identities["singleSolanaSlot"]);
    let single_evm = v2_identity_from(&identities["singleEvmSlotUnlocked"]);
    let dual = v2_identity_from(&identities["dualSlotSolanaUnlockedEvmLocked"]);
    assert_eq!(solana_request.validate_binding(&single_solana), Ok(()));
    assert_eq!(
        solana_request.validate_binding(&single_evm).unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );
    assert_eq!(
        eth_request.validate_binding(&single_solana).unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );
    assert_eq!(eth_request.validate_binding(&single_evm), Ok(()));
    assert_eq!(arb_request.validate_binding(&single_evm), Ok(()));
    assert_eq!(
        arb_request.validate_binding(&single_solana).unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );

    // Unlock state is per slot: unlocking Solana never authorizes EVM.
    assert_eq!(single_solana.validate_request(&solana_request), Ok(()));
    assert_eq!(single_evm.validate_request(&eth_request), Ok(()));
    assert_eq!(single_evm.validate_request(&arb_request), Ok(()));
    assert_eq!(dual.validate_request(&solana_request), Ok(()));
    assert_eq!(eth_request.validate_binding(&dual), Ok(()));
    assert_eq!(
        dual.validate_request(&eth_request).unwrap_err(),
        SignerProtocolError::SignerLocked
    );

    // An expected identity for the same slot but a different key/address is
    // rejected rather than substituted.
    let other_evm_key = EvmPublicKey::from_bytes([0x55u8; 64]).unwrap();
    let other_evm_address = EvmAddress::from_bytes([0x66u8; 20]).unwrap();
    let other_evm = SignerIdentityV2::single_evm_slot(
        other_evm_key,
        other_evm_address,
        SignerProvider::OpenSsl,
        SignerState::Unlocked,
    );
    assert_eq!(
        eth_request.validate_binding(&other_evm).unwrap_err(),
        SignerProtocolError::ExpectedIdentityMismatch
    );

    // A slot may narrow its reported chains; a chain it does not offer is a
    // chain mismatch even though the EVM capability knows about it.
    let eth_only_slot = SignerSlotIdentity::new(
        SignerKeySlot::EvmEcdsa,
        SignatureScheme::EvmEcdsa,
        SignerCapability::EvmEcdsa,
        vec![SignerChain::EthereumMainnet],
        evm_identity(),
        SignerState::Unlocked,
    )
    .unwrap();
    let eth_only_identity =
        SignerIdentityV2::new(2, SignerProvider::OpenSsl, vec![eth_only_slot]).unwrap();
    assert_eq!(eth_request.validate_binding(&eth_only_identity), Ok(()));
    assert_eq!(
        arb_request
            .validate_binding(&eth_only_identity)
            .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );

    // Construction rejects every broken binding.
    let make = |version, chain, slot, scheme, capability, identity| {
        SignMessageRequestV2::new(
            version,
            RequestId("req".to_string()),
            vec![1],
            digest(DIGEST_EVM),
            chain,
            slot,
            scheme,
            capability,
            identity,
            "ctx",
        )
    };
    assert_eq!(
        make(
            1,
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            solana_identity(),
        )
        .unwrap_err(),
        SignerProtocolError::UnsupportedProtocolVersion
    );
    assert_eq!(
        make(
            2,
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::EvmEcdsa,
            SignerCapability::SolanaEd25519,
            solana_identity(),
        )
        .unwrap_err(),
        SignerProtocolError::SchemeMismatch
    );
    assert_eq!(
        make(
            2,
            SignerChain::EthereumMainnet,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            solana_identity(),
        )
        .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        make(
            2,
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::SolanaEd25519,
            evm_identity(),
        )
        .unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );
    assert_eq!(
        make(
            2,
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            evm_identity(),
        )
        .unwrap_err(),
        SignerProtocolError::SchemeMismatch
    );
    assert_eq!(
        SignMessageRequestV2::new(
            2,
            RequestId("req".to_string()),
            Vec::new(),
            digest(DIGEST_EVM),
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "ctx",
        )
        .unwrap_err(),
        SignerProtocolError::InvalidRequest
    );
    assert!(
        make(
            2,
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
        )
        .is_ok()
    );

    // EVM messages larger than the Solana transaction limit are accepted: the
    // v2 signer envelope does not impose Solana-only size limits on EVM.
    let large_evm_message = vec![0x42u8; MAX_TRANSACTION_BYTES + 100];
    assert!(
        SignMessageRequestV2::new(
            2,
            RequestId("req-large".to_string()),
            large_evm_message,
            digest(DIGEST_EVM),
            SignerChain::ArbitrumOne,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "bridge-burn",
        )
        .is_ok()
    );
    assert_eq!(
        SignMessageRequestV2::new(
            2,
            RequestId("req-too-large".to_string()),
            vec![0u8; MAX_SIGNER_V2_MESSAGE_BYTES + 1],
            digest(DIGEST_EVM),
            SignerChain::ArbitrumOne,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "bridge-burn",
        )
        .unwrap_err(),
        SignerProtocolError::InvalidRequest
    );

    // v2 GetIdentity explicitly names the slot and capability.
    let get_solana_value = &requests["getIdentitySolana"];
    let get_solana: SignerGetIdentityRequestV2 =
        serde_json::from_value(get_solana_value.clone()).unwrap();
    assert_eq!(
        get_solana,
        SignerGetIdentityRequestV2::new(
            2,
            SignerKeySlot::SolanaEd25519,
            SignerCapability::SolanaEd25519,
        )
        .unwrap()
    );
    assert_eq!(
        serde_json::to_value(&get_solana).unwrap(),
        *get_solana_value
    );
    let get_evm_value = &requests["getIdentityEvm"];
    let get_evm: SignerGetIdentityRequestV2 =
        serde_json::from_value(get_evm_value.clone()).unwrap();
    assert_eq!(get_evm.slot(), SignerKeySlot::EvmEcdsa);
    assert_eq!(get_evm.capability(), SignerCapability::EvmEcdsa);
    assert_eq!(serde_json::to_value(&get_evm).unwrap(), *get_evm_value);
    assert_eq!(
        SignerGetIdentityRequestV2::new(1, SignerKeySlot::EvmEcdsa, SignerCapability::EvmEcdsa,)
            .unwrap_err(),
        SignerProtocolError::UnsupportedProtocolVersion
    );
    assert_eq!(
        SignerGetIdentityRequestV2::new(
            2,
            SignerKeySlot::SolanaEd25519,
            SignerCapability::EvmEcdsa,
        )
        .unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );

    // Request envelopes roundtrip with the fixture.
    let envelopes = &fixture["v2"]["requestEnvelopes"];
    for value in envelopes.as_object().unwrap().values() {
        let parsed: SignerRequestV2 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), *value);
    }
}

#[test]
fn v2_signed_messages_and_responses_bind_the_request_binding() {
    let fixture = fixture();
    let requests = &fixture["v2"]["requests"];
    let signed_values = &fixture["v2"]["signedMessages"];
    let solana_signed = v2_signed_from(&signed_values["solanaEd25519"]);
    let evm_signed = v2_signed_from(&signed_values["evmEcdsa"]);
    for (name, value) in signed_values.as_object().unwrap() {
        let parsed = v2_signed_from(value);
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            *value,
            "signed fixture {name} must roundtrip"
        );
        assert_no_secret_fields(value);
    }
    assert!(matches!(
        solana_signed.signature(),
        SignerSignature::Ed25519(_)
    ));
    assert_eq!(solana_signed.signature().scheme(), SignatureScheme::Ed25519);
    let SignerSignature::Ed25519(ed25519) = solana_signed.signature() else {
        unreachable!()
    };
    assert_eq!(ed25519.bytes().len(), 64);
    assert!(matches!(
        evm_signed.signature(),
        SignerSignature::EvmEcdsa(_)
    ));
    assert_eq!(evm_signed.signature().scheme(), SignatureScheme::EvmEcdsa);
    let SignerSignature::EvmEcdsa(evm_signature_value) = evm_signed.signature() else {
        unreachable!()
    };
    assert_eq!(evm_signature_value.bytes().len(), 65);
    assert_eq!(evm_signature_value.v(), 27);
    assert_eq!(evm_signature_value.r(), [0x11u8; 32]);
    assert_eq!(evm_signature_value.s(), [0x22u8; 32]);

    let solana_request = v2_request_from(&requests["signMessageSolana"]);
    let eth_request = v2_request_from(&requests["signMessageEvmEthereum"]);
    let arb_request = v2_request_from(&requests["signMessageEvmArbitrum"]);
    assert_eq!(
        solana_signed.validate_against_request(&solana_request),
        Ok(())
    );
    assert_eq!(evm_signed.validate_against_request(&eth_request), Ok(()));

    // Wrong request id/digest, wrong chain and a different signer identity for
    // the same slot are all rejected.
    let mut wrong_id = serde_json::to_value(&evm_signed).unwrap();
    wrong_id["request_id"] = json!("req-other");
    let wrong_id = v2_signed_from(&wrong_id);
    assert_eq!(
        wrong_id.validate_against_request(&eth_request).unwrap_err(),
        SignerProtocolError::InvalidRequest
    );
    let mut wrong_digest = serde_json::to_value(&evm_signed).unwrap();
    wrong_digest["message_digest"] = json!(DIGEST_SOLANA);
    let wrong_digest = v2_signed_from(&wrong_digest);
    assert_eq!(
        wrong_digest
            .validate_against_request(&eth_request)
            .unwrap_err(),
        SignerProtocolError::InvalidRequest
    );
    let mut wrong_chain = serde_json::to_value(&evm_signed).unwrap();
    wrong_chain["chain"] = json!("arbitrum_one");
    let wrong_chain = v2_signed_from(&wrong_chain);
    assert_eq!(wrong_chain.chain(), SignerChain::ArbitrumOne);
    assert_eq!(
        wrong_chain
            .validate_against_request(&eth_request)
            .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        wrong_chain.validate_against_request(&arb_request).ok(),
        None
    );
    let other_evm_signed = SignedMessageV2::new(
        2,
        RequestId("req-v2-evm-eth".to_string()),
        digest(DIGEST_EVM),
        SignatureScheme::EvmEcdsa,
        SignerChain::EthereumMainnet,
        SignerKeySlot::EvmEcdsa,
        SignerCapability::EvmEcdsa,
        SignerSlotPublicIdentity::evm_ecdsa(
            EvmPublicKey::from_bytes([0x55u8; 64]).unwrap(),
            EvmAddress::from_bytes([0x66u8; 20]).unwrap(),
        ),
        SignerSignature::EvmEcdsa(evm_signature()),
    )
    .unwrap();
    assert_eq!(
        other_evm_signed
            .validate_against_request(&eth_request)
            .unwrap_err(),
        SignerProtocolError::ExpectedIdentityMismatch
    );

    // Construction rejects scheme/chain/capability/version mismatches.
    let make = |version, scheme, chain, slot, capability, identity, signature| {
        SignedMessageV2::new(
            version,
            RequestId("req".to_string()),
            digest(DIGEST_EVM),
            scheme,
            chain,
            slot,
            capability,
            identity,
            signature,
        )
    };
    assert_eq!(
        make(
            1,
            SignatureScheme::EvmEcdsa,
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            SignerSignature::EvmEcdsa(evm_signature()),
        )
        .unwrap_err(),
        SignerProtocolError::UnsupportedProtocolVersion
    );
    assert_eq!(
        make(
            2,
            SignatureScheme::Ed25519,
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignerCapability::SolanaEd25519,
            solana_identity(),
            SignerSignature::EvmEcdsa(evm_signature()),
        )
        .unwrap_err(),
        SignerProtocolError::SchemeMismatch
    );
    assert_eq!(
        make(
            2,
            SignatureScheme::EvmEcdsa,
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            SignerSignature::EvmEcdsa(evm_signature()),
        )
        .unwrap_err(),
        SignerProtocolError::ChainMismatch
    );
    assert_eq!(
        make(
            2,
            SignatureScheme::EvmEcdsa,
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            solana_identity(),
            SignerSignature::EvmEcdsa(evm_signature()),
        )
        .unwrap_err(),
        SignerProtocolError::SchemeMismatch
    );

    // v2 response envelopes roundtrip, including the fixed protocol errors.
    let responses = &fixture["v2"]["responseEnvelopes"];
    for (name, value) in responses.as_object().unwrap() {
        let parsed: SignerResponseV2 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            *value,
            "response fixture {name} must roundtrip"
        );
        assert_no_secret_fields(value);
    }
    assert_eq!(
        serde_json::from_value::<SignerResponseV2>(
            responses["errorUnsupportedProtocolVersion"].clone()
        )
        .unwrap(),
        SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion)
    );
    assert_eq!(
        SignerProtocolError::UnsupportedProtocolVersion.as_str(),
        "UnsupportedProtocolVersion"
    );
    assert_eq!(
        SignerProtocolError::UnsupportedCapability.as_str(),
        "UnsupportedCapability"
    );
    assert_eq!(
        serde_json::to_value(SignerProtocolError::UnsupportedCapability).unwrap(),
        json!("unsupported_capability")
    );

    // The connection config shares construction/deserialization validation and
    // rejects unknown fields.
    let config = SignerConnectionConfig::new(
        uniclaviger_data::write::SignerSocketPath::parse("/tmp/signer.sock").unwrap(),
        65_536,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_value::<SignerConnectionConfig>(serde_json::to_value(&config).unwrap())
            .unwrap(),
        config
    );
    assert!(
        serde_json::from_value::<SignerConnectionConfig>(json!({
            "socket_path": "/tmp/signer.sock",
            "max_frame_bytes": 0
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<SignerConnectionConfig>(json!({
            "socket_path": "/tmp/signer.sock",
            "max_frame_bytes": 65_536,
            "passphrase": "must-not-be-accepted"
        }))
        .is_err()
    );
}

#[test]
fn protocol_negotiation_v1_compatibility_and_single_key_equivalence() {
    let fixture = fixture();
    let compat = &fixture["v2"]["compatibility"];

    // v2 client vs v1-only signer: explicit protocol-version error, never a
    // downgrade to another slot or scheme.
    for case in ["v2ClientVsV1OnlySignerEvm", "v2ClientVsV1OnlySignerSolana"] {
        let identity = v1_identity_from(&compat[case]["identity"]);
        let capability = match compat[case]["requiredCapability"].as_str().unwrap() {
            "solana_ed25519" => SignerCapability::SolanaEd25519,
            "evm_ecdsa" => SignerCapability::EvmEcdsa,
            other => panic!("unknown capability {other}"),
        };
        let error = identity.negotiate_v2(capability).unwrap_err();
        assert_eq!(error, SignerProtocolError::UnsupportedProtocolVersion);
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            compat[case]["expectedError"]
        );
    }
    // A v1-shaped identity that falsely claims version 2 still cannot offer
    // the EVM capability.
    let claimed_v2 = SignerIdentity::new(
        2,
        SignatureScheme::Ed25519,
        solana_key(),
        vec![Network::MainnetBeta],
        SignerProvider::OpenSsl,
        SignerState::Unlocked,
    )
    .unwrap();
    assert_eq!(
        claimed_v2
            .negotiate_v2(SignerCapability::EvmEcdsa)
            .unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );
    assert_eq!(
        claimed_v2.negotiate_v2(SignerCapability::SolanaEd25519),
        Ok(())
    );

    // Old single-key startup equals one Solana slot.
    let v1_identity =
        v1_identity_from(&compat["v1SingleKeyEquivalentSingleSolanaSlot"]["identity"]);
    let expected_v2 =
        v2_identity_from(&compat["v1SingleKeyEquivalentSingleSolanaSlot"]["expectedV2Identity"]);
    assert_eq!(
        SignerIdentityV2::from_v1_single_key(&v1_identity).unwrap(),
        expected_v2
    );
    assert_eq!(
        SignerIdentityV2::from_v1_single_key(&v1_identity)
            .unwrap()
            .slots()
            .len(),
        1
    );

    // A v2 signer accepts a v1 request only under the Solana-only condition
    // and maps it to the single Solana slot with its expected identity.
    let solana_only = v2_identity_from(&compat["v2SignerAcceptsV1RequestSolanaOnly"]["identity"]);
    let v1_request: SignMessageRequest =
        serde_json::from_value(compat["v2SignerAcceptsV1RequestSolanaOnly"]["v1Request"].clone())
            .unwrap();
    let expected_request =
        v2_request_from(&compat["v2SignerAcceptsV1RequestSolanaOnly"]["expectedV2Request"]);
    let bound = solana_only.bind_v1_request(&v1_request).unwrap();
    assert_eq!(bound, expected_request);
    assert_eq!(solana_only.validate_request(&bound), Ok(()));
    assert_eq!(
        serde_json::to_value(&bound).unwrap(),
        compat["v2SignerAcceptsV1RequestSolanaOnly"]["expectedV2Request"]
    );

    // Dual-slot identity accepts v1 only on its Solana slot; the EVM slot is
    // never selected or substituted for a v1 request.
    let identities = &fixture["v2"]["identities"];
    let dual = v2_identity_from(&identities["dualSlotSolanaUnlockedEvmLocked"]);
    assert_eq!(dual.bind_v1_request(&v1_request).unwrap(), expected_request);

    // EVM-only identity rejects v1 requests instead of falling back.
    let single_evm = v2_identity_from(&identities["singleEvmSlotUnlocked"]);
    assert_eq!(
        single_evm.bind_v1_request(&v1_request).unwrap_err(),
        SignerProtocolError::UnsupportedCapability
    );

    // A v1 request with a Solana non-mainnet network is not accepted.
    let mut devnet_value = compat["v2SignerAcceptsV1RequestSolanaOnly"]["v1Request"].clone();
    devnet_value["network"] = json!("devnet");
    let devnet_request: SignMessageRequest = serde_json::from_value(devnet_value).unwrap();
    assert_eq!(
        solana_only.bind_v1_request(&devnet_request).unwrap_err(),
        SignerProtocolError::ChainMismatch
    );

    // Old single-key equivalent identity rejects an EVM request.
    let evm_request = v2_request_from(&compat["evmRequestToSolanaOnlyIdentity"]["request"]);
    let target_identity = v2_identity_from(&compat["evmRequestToSolanaOnlyIdentity"]["identity"]);
    let error = target_identity.validate_request(&evm_request).unwrap_err();
    assert_eq!(error, SignerProtocolError::UnsupportedCapability);
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        compat["evmRequestToSolanaOnlyIdentity"]["expectedError"]
    );

    // Unlocking the Solana slot does not authorize the locked EVM slot.
    let dual_identity = v2_identity_from(&compat["evmRequestToDualSlotWhileEvmLocked"]["identity"]);
    let dual_request = v2_request_from(&compat["evmRequestToDualSlotWhileEvmLocked"]["request"]);
    let error = dual_identity.validate_request(&dual_request).unwrap_err();
    assert_eq!(error, SignerProtocolError::SignerLocked);
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        compat["evmRequestToDualSlotWhileEvmLocked"]["expectedError"]
    );
}

#[test]
fn invalid_fixture_vectors_fail_closed_without_echoing_input() {
    let fixture = fixture();
    let invalid = fixture["v2"]["invalid"].as_array().unwrap();
    assert!(!invalid.is_empty());
    for entry in invalid {
        let name = entry["name"].as_str().unwrap();
        let value = entry["value"].clone();
        let error = match entry["type"].as_str().unwrap() {
            "SignerIdentity" => serde_json::from_value::<SignerIdentity>(value).unwrap_err(),
            "SignerSlotIdentity" => {
                serde_json::from_value::<SignerSlotIdentity>(value).unwrap_err()
            }
            "SignerIdentityV2" => serde_json::from_value::<SignerIdentityV2>(value).unwrap_err(),
            "SignMessageRequestV2" => {
                serde_json::from_value::<SignMessageRequestV2>(value).unwrap_err()
            }
            "SignerGetIdentityRequestV2" => {
                serde_json::from_value::<SignerGetIdentityRequestV2>(value).unwrap_err()
            }
            "SignedMessageV2" => serde_json::from_value::<SignedMessageV2>(value).unwrap_err(),
            other => panic!("unknown invalid fixture type {other} in {name}"),
        };
        let text = error.to_string();
        assert!(!text.is_empty(), "invalid fixture {name} needs a reason");
        for secret in [
            "must-not-be-accepted",
            "1111111111111111111111111111111111111111111111111111111111111111",
        ] {
            assert!(
                !text.contains(secret),
                "invalid fixture {name} echoed rejected input: {text}"
            );
        }
    }

    // A v2 request/envelope carrying the v1 protocol version is rejected.
    let mut request_value = fixture["v2"]["requests"]["signMessageSolana"].clone();
    request_value["protocol_version"] = json!(1);
    assert!(serde_json::from_value::<SignMessageRequestV2>(request_value).is_err());

    // Request construction rejects a missing request id and empty context too.
    let base = || {
        SignMessageRequestV2::new(
            2,
            RequestId("req".to_string()),
            vec![1],
            digest(DIGEST_EVM),
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "ctx",
        )
    };
    assert!(base().is_ok());
    assert!(
        SignMessageRequestV2::new(
            2,
            RequestId(String::new()),
            vec![1],
            digest(DIGEST_EVM),
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "ctx",
        )
        .is_err()
    );
    assert!(
        SignMessageRequestV2::new(
            2,
            RequestId("req".to_string()),
            vec![1],
            digest(DIGEST_EVM),
            SignerChain::EthereumMainnet,
            SignerKeySlot::EvmEcdsa,
            SignatureScheme::EvmEcdsa,
            SignerCapability::EvmEcdsa,
            evm_identity(),
            "",
        )
        .is_err()
    );
}

const EVENT_FIXTURE: &str =
    include_str!("../../../../fixtures/transactions/signer-event-capability-v2.json");

#[test]
fn event_account_capability_v2_fixture_binds_transfer_step_chain_public_key_and_digest() {
    let fixture: Value = serde_json::from_str(EVENT_FIXTURE).unwrap();
    assert_eq!(fixture["secretMaterial"], json!(false));

    let allocate_request: SignerAllocateEventAccountRequest =
        serde_json::from_value(fixture["allocateRequest"].clone()).unwrap();
    let allocation: SignerEventAccountAllocation =
        serde_json::from_value(fixture["allocation"].clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&allocate_request).unwrap(),
        fixture["allocateRequest"]
    );
    assert_eq!(
        serde_json::to_value(&allocation).unwrap(),
        fixture["allocation"]
    );
    assert_eq!(
        allocation.handle().as_str(),
        "event-0123456789abcdef0123456789abcdef"
    );
    assert_eq!(allocation.event_public_key(), &solana_key());
    assert_eq!(allocation.capability_expires_at_ms(), 300_000);
    assert_eq!(
        allocate_request.capability(),
        SignerEventAccountCapability::SolanaBurnEventEd25519
    );

    let sign_request: SignerSignEventAccountRequest =
        serde_json::from_value(fixture["signRequest"].clone()).unwrap();
    let event_signature: SignerEventAccountSignature =
        serde_json::from_value(fixture["eventSignature"].clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&sign_request).unwrap(),
        fixture["signRequest"]
    );
    assert_eq!(
        serde_json::to_value(&event_signature).unwrap(),
        fixture["eventSignature"]
    );
    assert_eq!(
        event_signature.validate_against_request(&sign_request),
        Ok(())
    );
    assert_eq!(event_signature.signature().bytes().len(), 64);

    let retire_request: SignerRetireEventAccountRequest =
        serde_json::from_value(fixture["retireRequest"].clone()).unwrap();
    let retirement: SignerEventAccountRetirement =
        serde_json::from_value(fixture["retirement"].clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&retire_request).unwrap(),
        fixture["retireRequest"]
    );
    assert_eq!(
        serde_json::to_value(&retirement).unwrap(),
        fixture["retirement"]
    );
    assert!(retirement.retired());

    for value in fixture["requestEnvelopes"].as_object().unwrap().values() {
        let parsed: SignerRequestV2 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), *value);
        assert_no_secret_fields(value);
    }
    for value in fixture["responseEnvelopes"].as_object().unwrap().values() {
        let parsed: SignerResponseV2 = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), *value);
        assert_no_secret_fields(value);
    }

    // Wrong transfer, step, chain, public key or digest fails closed.
    let mut wrong_transfer = fixture["signRequest"].clone();
    wrong_transfer["transfer_id"] = json!("bridge-other");
    let wrong_transfer: SignerSignEventAccountRequest =
        serde_json::from_value(wrong_transfer).unwrap();
    assert_eq!(
        event_signature
            .validate_against_request(&wrong_transfer)
            .unwrap_err(),
        SignerProtocolError::EventAccountBindingMismatch
    );
    let mut wrong_step = fixture["allocateRequest"].clone();
    wrong_step["step"] = json!("receive");
    assert!(serde_json::from_value::<SignerAllocateEventAccountRequest>(wrong_step).is_err());
    let mut wrong_chain = fixture["allocateRequest"].clone();
    wrong_chain["chain"] = json!("ethereum_mainnet");
    assert!(serde_json::from_value::<SignerAllocateEventAccountRequest>(wrong_chain).is_err());
    let mut wrong_key = fixture["signRequest"].clone();
    wrong_key["event_public_key"] = json!("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a");
    let wrong_key: SignerSignEventAccountRequest = serde_json::from_value(wrong_key).unwrap();
    assert_eq!(
        event_signature
            .validate_against_request(&wrong_key)
            .unwrap_err(),
        SignerProtocolError::EventAccountBindingMismatch
    );
    let mut wrong_digest = fixture["eventSignature"].clone();
    wrong_digest["message_digest"] =
        json!("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
    let wrong_digest: SignerEventAccountSignature = serde_json::from_value(wrong_digest).unwrap();
    assert_eq!(
        wrong_digest
            .validate_against_request(&sign_request)
            .unwrap_err(),
        SignerProtocolError::InvalidRequest
    );
    // Wrong step/chain for the sign and retire requests are rejected at
    // construction (including EVM chains and non-burn steps).
    assert!(
        SignerSignEventAccountRequest::new(
            2,
            RequestId("req-wrong".to_string()),
            allocation.handle().clone(),
            allocation.transfer_id().clone(),
            BridgeWriteStep::Receive,
            SignerChain::SolanaMainnetBeta,
            SignerEventAccountCapability::SolanaBurnEventEd25519,
            allocation.event_public_key().clone(),
            vec![1, 2, 3, 4],
            sign_request.message_digest(),
        )
        .is_err()
    );
    assert!(
        SignerSignEventAccountRequest::new(
            2,
            RequestId("req-wrong".to_string()),
            allocation.handle().clone(),
            allocation.transfer_id().clone(),
            BridgeWriteStep::Burn,
            SignerChain::EthereumMainnet,
            SignerEventAccountCapability::SolanaBurnEventEd25519,
            allocation.event_public_key().clone(),
            vec![1, 2, 3, 4],
            sign_request.message_digest(),
        )
        .is_err()
    );
    assert!(
        SignerRetireEventAccountRequest::new(
            2,
            allocation.handle().clone(),
            allocation.transfer_id().clone(),
            BridgeWriteStep::Burn,
            SignerChain::ArbitrumOne,
            SignerEventAccountCapability::SolanaBurnEventEd25519,
            allocation.event_public_key().clone(),
        )
        .is_err()
    );

    // The v1 wire request enum cannot see event-account allocation.
    assert!(
        serde_json::from_str::<SignerRequest>(
            r#"{"allocate_event_account":{"protocol_version":2}}"#
        )
        .is_err()
    );
}
