//! Offline profile contract tests against the frozen F05 bridge fixtures.

use serde_json::Value;
use uniclaviger_data::bridge::{BridgeChain, EvmAddress, NativeUsdcAsset};
use uniclaviger_evm::{ContractRole, EvmError, EvmProfile};

const ETHEREUM_FIXTURE: &str =
    include_str!("../../../../fixtures/bridge/profiles/ethereum-mainnet.json");
const ARBITRUM_FIXTURE: &str =
    include_str!("../../../../fixtures/bridge/profiles/arbitrum-one.json");
const BINDINGS_FIXTURE: &str = include_str!("../../../../fixtures/bridge/profiles/bindings.json");

fn profile_value(text: &str) -> Value {
    let root: Value = serde_json::from_str(text).expect("profile fixture json");
    root["vectors"][0]["value"].clone()
}

fn address(value: &Value) -> EvmAddress {
    EvmAddress::parse(value.as_str().expect("address string")).expect("canonical address")
}

#[test]
fn profile_constants_match_frozen_fixtures() {
    let eth = EvmProfile::ethereum_mainnet();
    let eth_fixture = profile_value(ETHEREUM_FIXTURE);
    assert_eq!(eth.profile_id(), eth_fixture["profileId"].as_str().unwrap());
    assert_eq!(
        eth.display_name(),
        eth_fixture["displayName"].as_str().unwrap()
    );
    assert_eq!(eth.chain(), BridgeChain::EthereumMainnet);
    assert_eq!(eth.chain_id(), eth_fixture["chainId"].as_u64().unwrap());
    assert_eq!(
        eth.cctp_domain(),
        eth_fixture["cctpDomain"].as_u64().unwrap() as u32
    );
    assert_eq!(
        eth.native_usdc(),
        address(&eth_fixture["nativeUsdc"]["address"])
    );
    assert_eq!(
        eth.token_messenger_v2(),
        address(&eth_fixture["contracts"]["tokenMessengerV2"])
    );
    assert_eq!(
        eth.message_transmitter_v2(),
        address(&eth_fixture["contracts"]["messageTransmitterV2"])
    );
    assert_eq!(
        eth.spender_allowlist(),
        eth_fixture["spenderAllowlist"]
            .as_array()
            .unwrap()
            .iter()
            .map(address)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        eth.public_rpc_default(),
        eth_fixture["publicRpcDefault"].as_str().unwrap()
    );
    assert_eq!(
        eth.endpoint_flag(),
        eth_fixture["endpointPolicy"]["flag"].as_str().unwrap()
    );
    assert_eq!(
        eth.endpoint_env(),
        eth_fixture["endpointPolicy"]["env"].as_str().unwrap()
    );
    assert_eq!(
        eth.explorer_base_url(),
        eth_fixture["explorerBaseUrl"].as_str().unwrap()
    );
    assert_eq!(
        eth.native_gas_symbol(),
        eth_fixture["nativeGasSymbol"].as_str().unwrap()
    );
    assert_eq!(
        eth.min_finality_threshold(uniclaviger_data::bridge::BridgeMode::Standard),
        eth_fixture["finality"]["standardThreshold"]
            .as_u64()
            .unwrap() as u32
    );
    assert_eq!(
        eth.min_finality_threshold(uniclaviger_data::bridge::BridgeMode::Fast),
        eth_fixture["finality"]["fastThreshold"].as_u64().unwrap() as u32
    );

    let arb = EvmProfile::arbitrum_one();
    let arb_fixture = profile_value(ARBITRUM_FIXTURE);
    assert_eq!(arb.profile_id(), arb_fixture["profileId"].as_str().unwrap());
    assert_eq!(
        arb.display_name(),
        arb_fixture["displayName"].as_str().unwrap()
    );
    assert_eq!(arb.chain(), BridgeChain::ArbitrumOne);
    assert_eq!(arb.chain_id(), arb_fixture["chainId"].as_u64().unwrap());
    assert_eq!(
        arb.cctp_domain(),
        arb_fixture["cctpDomain"].as_u64().unwrap() as u32
    );
    assert_eq!(
        arb.native_usdc(),
        address(&arb_fixture["nativeUsdc"]["address"])
    );
    assert_eq!(
        arb.token_messenger_v2(),
        address(&arb_fixture["contracts"]["tokenMessengerV2"])
    );
    assert_eq!(
        arb.message_transmitter_v2(),
        address(&arb_fixture["contracts"]["messageTransmitterV2"])
    );
    assert_eq!(
        arb.spender_allowlist(),
        arb_fixture["spenderAllowlist"]
            .as_array()
            .unwrap()
            .iter()
            .map(address)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        arb.public_rpc_default(),
        arb_fixture["publicRpcDefault"].as_str().unwrap()
    );
    assert_eq!(
        arb.endpoint_flag(),
        arb_fixture["endpointPolicy"]["flag"].as_str().unwrap()
    );
    assert_eq!(
        arb.endpoint_env(),
        arb_fixture["endpointPolicy"]["env"].as_str().unwrap()
    );
    assert_eq!(
        arb.explorer_base_url(),
        arb_fixture["explorerBaseUrl"].as_str().unwrap()
    );
    assert_eq!(
        arb.native_gas_symbol(),
        arb_fixture["nativeGasSymbol"].as_str().unwrap()
    );
    assert_eq!(
        arb.min_finality_threshold(uniclaviger_data::bridge::BridgeMode::Standard),
        arb_fixture["finality"]["standardThreshold"]
            .as_u64()
            .unwrap() as u32
    );
    assert_eq!(
        arb.min_finality_threshold(uniclaviger_data::bridge::BridgeMode::Fast),
        arb_fixture["finality"]["fastThreshold"].as_u64().unwrap() as u32
    );
}

#[test]
fn profiles_are_distinct_immutable_and_select_only_evm_chains() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();
    assert!(std::ptr::eq(eth, EvmProfile::ethereum_mainnet()));
    assert!(std::ptr::eq(arb, EvmProfile::arbitrum_one()));
    assert_ne!(eth.chain_id(), arb.chain_id());
    assert_ne!(eth.cctp_domain(), arb.cctp_domain());
    assert_ne!(eth.native_usdc(), arb.native_usdc());
    assert_ne!(eth.public_rpc_default(), arb.public_rpc_default());
    assert_ne!(eth.endpoint_flag(), arb.endpoint_flag());
    assert_ne!(eth.endpoint_env(), arb.endpoint_env());

    assert!(std::ptr::eq(
        EvmProfile::select(BridgeChain::EthereumMainnet).unwrap(),
        eth
    ));
    assert!(std::ptr::eq(
        EvmProfile::select(BridgeChain::ArbitrumOne).unwrap(),
        arb
    ));
    assert_eq!(
        EvmProfile::select(BridgeChain::SolanaMainnetBeta).err(),
        Some(EvmError::UnsupportedNetwork)
    );
}

#[test]
fn frozen_cross_wired_bindings_are_rejected() {
    let root: Value = serde_json::from_str(BINDINGS_FIXTURE).expect("bindings json");
    let vectors = root["vectors"].as_array().unwrap();
    let find = |id: &str| -> Value {
        vectors
            .iter()
            .find(|vector| vector["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("missing binding vector {id}"))["value"]
            .clone()
    };
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();

    let vector = find("binding.reject.ethereum-profile-with-arbitrum-chain-id");
    assert_eq!(
        eth.verify_chain_id(vector["chainId"].as_u64().unwrap()),
        Err(EvmError::ProfileMismatch)
    );
    let vector = find("binding.reject.ethereum-profile-with-arbitrum-domain");
    assert_eq!(
        eth.verify_cctp_domain(vector["cctpDomain"].as_u64().unwrap() as u32),
        Err(EvmError::ProfileMismatch)
    );
    let vector = find("binding.reject.arbitrum-profile-with-ethereum-chain-id");
    assert_eq!(
        arb.verify_chain_id(vector["chainId"].as_u64().unwrap()),
        Err(EvmError::ProfileMismatch)
    );
    let vector = find("binding.reject.arbitrum-profile-with-ethereum-domain");
    assert_eq!(
        arb.verify_cctp_domain(vector["cctpDomain"].as_u64().unwrap() as u32),
        Err(EvmError::ProfileMismatch)
    );
    let vector = find("binding.reject.ethereum-profile-with-arbitrum-usdc");
    assert_eq!(
        eth.verify_native_usdc_address(&address(&vector["nativeUsdcAddress"])),
        Err(EvmError::WrongAsset)
    );
    let vector = find("binding.reject.arbitrum-profile-with-ethereum-usdc");
    assert_eq!(
        arb.verify_native_usdc_address(&address(&vector["nativeUsdcAddress"])),
        Err(EvmError::WrongAsset)
    );
    let vector = find("binding.reject.solana-profile-with-evm-domain");
    assert_eq!(
        vector["expected"]["reasonCode"].as_str(),
        Some("WrongDomain")
    );
    assert_eq!(
        EvmProfile::select(BridgeChain::SolanaMainnetBeta).err(),
        Some(EvmError::UnsupportedNetwork)
    );
}

#[test]
fn wrong_contract_and_spender_bindings_are_rejected() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb_native = arb_native_usdc();
    let random = EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap();

    assert_eq!(
        eth.verify_contract(ContractRole::NativeUsdc, &arb_native),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        eth.verify_contract(ContractRole::TokenMessengerV2, &random),
        Err(EvmError::ProfileMismatch)
    );
    assert_eq!(
        eth.verify_contract(ContractRole::MessageTransmitterV2, &random),
        Err(EvmError::ProfileMismatch)
    );
    assert_eq!(
        eth.verify_contract(ContractRole::TokenMessengerV2, &eth.token_messenger_v2()),
        Ok(())
    );
    assert_eq!(
        eth.verify_contract(
            ContractRole::MessageTransmitterV2,
            &eth.message_transmitter_v2()
        ),
        Ok(())
    );

    assert_eq!(eth.verify_spender(&eth.token_messenger_v2()), Ok(()));
    assert_eq!(
        eth.verify_spender(&random),
        Err(EvmError::SpenderNotAllowed)
    );
    assert!(eth.is_allowed_spender(&eth.token_messenger_v2()));
    assert!(!eth.is_allowed_spender(&random));
    assert_eq!(eth.spender_allowlist().len(), 1);
}

#[test]
fn native_usdc_asset_must_match_profile_chain_and_address() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();
    let eth_asset = NativeUsdcAsset::evm(BridgeChain::EthereumMainnet, eth.native_usdc()).unwrap();
    let arb_asset = NativeUsdcAsset::evm(BridgeChain::ArbitrumOne, arb.native_usdc()).unwrap();
    assert_eq!(eth.verify_native_usdc(&eth_asset), Ok(()));
    assert_eq!(arb.verify_native_usdc(&arb_asset), Ok(()));
    assert_eq!(
        eth.verify_native_usdc(&arb_asset),
        Err(EvmError::ProfileMismatch)
    );
    let wrong_chain_asset =
        NativeUsdcAsset::evm(BridgeChain::EthereumMainnet, arb.native_usdc()).unwrap();
    assert_eq!(
        eth.verify_native_usdc(&wrong_chain_asset),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        eth.verify_source_chain(BridgeChain::EthereumMainnet),
        Ok(())
    );
    assert_eq!(
        eth.verify_source_chain(BridgeChain::ArbitrumOne),
        Err(EvmError::ProfileMismatch)
    );
    assert_eq!(
        eth.verify_source_chain(BridgeChain::SolanaMainnetBeta),
        Err(EvmError::ProfileMismatch)
    );
}

fn arb_native_usdc() -> EvmAddress {
    EvmAddress::parse("0xaf88d065e77c8cC2239327C5EDb3A432268e5831").unwrap()
}
