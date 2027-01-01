//! Offline calldata, selector, Keccak-256, EIP-1559 codec, fee-bound and RPC
//! method tests with independent ABI/RLP vectors.

use serde_json::Value;
use std::cell::RefCell;
use std::collections::VecDeque;
use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, BridgeRecipient, EvmAddress, EvmTransactionHash, SolanaUsdcRecipient,
    UsdcAmount, UsdcFee,
};
use uniclaviger_data::shapes::{MintId, WalletAddress};
use uniclaviger_evm::{
    BuildApprovalInput, BuildApprovalTask, BuildBurnInput, BuildBurnTask, BuildReceiveInput,
    BuildReceiveTask, DecodeTransactionInput, DecodeTransactionOutcome, DecodeTransactionTask,
    DecodedEvmTransaction, EncodeTransactionInput, EncodeTransactionTask, EncodedEvmTransaction,
    EstimateGasTask, EvmCall, EvmError, EvmFeeBound, EvmFeeQuote, EvmHttpRequest, EvmHttpResponse,
    EvmProfile, EvmProgress, EvmResultClass, EvmRpcTransport, EvmTask, EvmTransaction,
    EvmTransportError, EvmU256, FrozenEvmTransaction, ReadAllowanceTask, ReadFeeQuoteTask,
    ReadNonceTask, ValidateCallInput, ValidateCallOutcome, ValidateCallTask, VerifyAndFreezeInput,
    VerifyAndFreezeTask, VerifySignatureInput, VerifySignatureOutcome, VerifySignatureTask,
    keccak256, keccak256_hex, resolve_endpoint,
};

const SELECTOR_APPROVE: [u8; 4] = [0x09, 0x5e, 0xa7, 0xb3];
const SELECTOR_ALLOWANCE: [u8; 4] = [0xdd, 0x62, 0xed, 0x3e];
const SELECTOR_DEPOSIT_FOR_BURN: [u8; 4] = [0x8e, 0x02, 0x50, 0xee];
const SELECTOR_RECEIVE_MESSAGE: [u8; 4] = [0x57, 0xec, 0xfd, 0x28];

const BURN_MESSAGES: &str = include_str!("../../../../fixtures/bridge/messages/burn-messages.json");

struct FakeTransport {
    requests: RefCell<Vec<EvmHttpRequest>>,
    responses: RefCell<VecDeque<Result<EvmHttpResponse, EvmTransportError>>>,
}

impl FakeTransport {
    fn ok(result: Value) -> Self {
        Self::sequence(vec![result])
    }

    fn sequence(results: Vec<Value>) -> Self {
        let responses = results
            .into_iter()
            .map(|result| {
                Ok(EvmHttpResponse {
                    status: 200,
                    body: serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": result})
                        .to_string(),
                })
            })
            .collect();
        Self {
            requests: RefCell::new(Vec::new()),
            responses: RefCell::new(responses),
        }
    }

    fn requests(&self) -> Vec<EvmHttpRequest> {
        self.requests.borrow().clone()
    }
}

impl EvmRpcTransport for FakeTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        self.requests.borrow_mut().push(request.clone());
        let mut responses = self.responses.borrow_mut();
        if responses.len() > 1 {
            responses.pop_front().expect("queued response")
        } else {
            responses.front().cloned().expect("FakeTransport response")
        }
    }
}

fn spender() -> EvmAddress {
    EvmProfile::ethereum_mainnet().token_messenger_v2()
}

fn owner() -> EvmAddress {
    EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap()
}

fn decode_hex(text: &str) -> Vec<u8> {
    let hex = text.strip_prefix("0x").unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn encode_hex(bytes: &[u8]) -> String {
    format!(
        "0x{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn solana_recipient() -> BridgeRecipient {
    let owner = WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap();
    let mint = MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string());
    let ata = WalletAddress::parse("378XdUDfAMrGFQM3SZr5KK91bWb1spob78HEwA9fGg9H").unwrap();
    let recipient =
        SolanaUsdcRecipient::new(owner.clone(), mint.clone(), ata, mint, owner).unwrap();
    BridgeRecipient::solana(recipient).unwrap()
}

fn fixture_message(route: &str, mode: &str) -> Vec<u8> {
    let root: Value = serde_json::from_str(BURN_MESSAGES).unwrap();
    let vector = root["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| {
            vector["value"]["routeId"].as_str() == Some(route)
                && vector["value"]["mode"].as_str() == Some(mode)
        })
        .expect("message vector");
    decode_hex(vector["value"]["rawHex"].as_str().unwrap())
}

fn rlp_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 {
        return vec![bytes[0]];
    }
    let mut out = Vec::new();
    if bytes.len() <= 55 {
        out.push(0x80 + bytes.len() as u8);
    } else {
        let len = bytes.len() as u64;
        let len_bytes = minimal_u64(len);
        out.push(0xb7 + len_bytes.len() as u8);
        out.extend_from_slice(&len_bytes);
    }
    out.extend_from_slice(bytes);
    out
}

fn minimal_u64(value: u64) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap();
    bytes[start..].to_vec()
}

fn rlp_list(items: &[Vec<u8>]) -> Vec<u8> {
    let payload: Vec<u8> = items.concat();
    let mut out = Vec::new();
    if payload.len() <= 55 {
        out.push(0xc0 + payload.len() as u8);
    } else {
        let len_bytes = minimal_u64(payload.len() as u64);
        out.push(0xf7 + len_bytes.len() as u8);
        out.extend_from_slice(&len_bytes);
    }
    out.extend_from_slice(&payload);
    out
}

fn raw_signed_tx(chain_id: u64, to: [u8; 20], data: &[u8], signature: &[u8; 65]) -> Vec<u8> {
    let mut r = signature[..32].to_vec();
    while r.first() == Some(&0) {
        r.remove(0);
    }
    let mut s = signature[32..64].to_vec();
    while s.first() == Some(&0) {
        s.remove(0);
    }
    let parity = if signature[64] == 28 {
        vec![1]
    } else {
        Vec::new()
    };
    let fields = vec![
        rlp_bytes(&minimal_u64(chain_id)),
        rlp_bytes(&minimal_u64(1)),
        rlp_bytes(&minimal_u64(1_000_000_000)),
        rlp_bytes(&minimal_u64(30_000_000_000)),
        rlp_bytes(&minimal_u64(210_000)),
        rlp_bytes(&to),
        rlp_bytes(&[]),
        rlp_bytes(data),
        rlp_list(&[]),
        rlp_bytes(&parity),
        rlp_bytes(&r),
        rlp_bytes(&s),
    ];
    let mut out = vec![0x02];
    out.extend_from_slice(&rlp_list(&fields));
    out
}

fn test_signature() -> [u8; 65] {
    let mut signature = [0u8; 65];
    signature[..32].copy_from_slice(&[0x11; 32]);
    signature[32..64].copy_from_slice(&[0x22; 32]);
    signature[64] = 27;
    signature
}

fn approval_call(profile: &'static EvmProfile, spender: EvmAddress, amount: UsdcAmount) -> EvmCall {
    BuildApprovalTask::new()
        .run(BuildApprovalInput {
            profile,
            spender,
            amount,
        })
        .into_result()
        .unwrap()
}

fn validate_call(profile: &'static EvmProfile, call: &EvmCall) -> ValidateCallOutcome {
    ValidateCallTask::new().run(ValidateCallInput { profile, call })
}

fn encode_from_quote(
    chain: BridgeChain,
    nonce: u64,
    fee: &EvmFeeQuote,
    gas_limit: u64,
    call: &EvmCall,
) -> EncodedEvmTransaction {
    EncodeTransactionTask::new()
        .run(EncodeTransactionInput::Quote {
            chain,
            nonce,
            fee,
            gas_limit,
            call,
            access_list: Vec::new(),
        })
        .into_result()
        .unwrap()
}

fn encode_signed_transaction_checked(
    transaction: &EvmTransaction,
    signature: &[u8; 65],
) -> Result<EncodedEvmTransaction, EvmError> {
    EncodeTransactionTask::new()
        .run(EncodeTransactionInput::Signed {
            transaction,
            signature,
        })
        .into_result()
}

fn decode_transaction_outcome(bytes: &[u8]) -> DecodeTransactionOutcome {
    DecodeTransactionTask::new().run(DecodeTransactionInput { bytes })
}

fn decode_transaction_checked(bytes: &[u8]) -> Result<DecodedEvmTransaction, EvmError> {
    decode_transaction_outcome(bytes).into_result()
}

fn verify_and_freeze_checked(
    profile: &'static EvmProfile,
    bytes: &[u8],
) -> Result<FrozenEvmTransaction, EvmError> {
    VerifyAndFreezeTask::new()
        .run(VerifyAndFreezeInput { profile, bytes })
        .into_result()
}

#[test]
fn fixed_selectors_match_keccak_signatures() {
    let eth = EvmProfile::ethereum_mainnet();
    assert_eq!(
        &keccak256(b"approve(address,uint256)")[..4],
        &SELECTOR_APPROVE
    );
    assert_eq!(
        &keccak256(b"allowance(address,address)")[..4],
        &SELECTOR_ALLOWANCE
    );
    assert_eq!(
        &keccak256(b"depositForBurn(uint256,uint32,bytes32,address,bytes32,uint256,uint32)")[..4],
        &SELECTOR_DEPOSIT_FOR_BURN
    );
    assert_eq!(
        &keccak256(b"receiveMessage(bytes,bytes)")[..4],
        &SELECTOR_RECEIVE_MESSAGE
    );

    let approve = approval_call(eth, spender(), UsdcAmount::new(1).unwrap());
    assert_eq!(&approve.data()[..4], &SELECTOR_APPROVE);
    let burn = BuildBurnTask::new()
        .run(BuildBurnInput {
            profile: eth,
            amount: UsdcAmount::new(100_000_000).unwrap(),
            recipient: solana_recipient(),
            max_fee: UsdcFee::new(10_000).unwrap(),
            mode: BridgeMode::Standard,
        })
        .into_result()
        .unwrap();
    assert_eq!(&burn.data()[..4], &SELECTOR_DEPOSIT_FOR_BURN);
    let receive = BuildReceiveTask::new()
        .run(BuildReceiveInput {
            profile: eth,
            message: b"message",
            attestation: b"attestation",
        })
        .into_result()
        .unwrap();
    assert_eq!(&receive.data()[..4], &SELECTOR_RECEIVE_MESSAGE);
    let endpoint = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();
    let transport = FakeTransport::ok(Value::String(format!("0x{}", "00".repeat(32))));
    let outcome = ReadAllowanceTask::new(&transport, eth, endpoint)
        .unwrap()
        .run(&owner(), &spender());
    assert_eq!(outcome.error, None);
    let body: Value = serde_json::from_str(&transport.requests()[0].body).unwrap();
    let data = decode_hex(body["params"][0]["data"].as_str().unwrap());
    assert_eq!(&data[..4], &SELECTOR_ALLOWANCE);
}

#[test]
fn keccak256_matches_empty_and_fixture_burn_message_vectors() {
    assert_eq!(
        keccak256_hex(b""),
        "0xc5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470"
    );
    let root: Value = serde_json::from_str(BURN_MESSAGES).unwrap();
    for vector in root["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|vector| vector["value"]["caseKind"].as_str() == Some("valid"))
    {
        let raw = decode_hex(vector["value"]["rawHex"].as_str().unwrap());
        let expected = vector["value"]["messageHashKeccak256"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(keccak256_hex(&raw), expected);
    }
}

#[test]
fn approve_calldata_is_exact_required_amount_for_designated_spender() {
    let eth = EvmProfile::ethereum_mainnet();
    let amount = UsdcAmount::new(123_456_789).unwrap();
    let call = approval_call(eth, spender(), amount);
    assert_eq!(call.to(), &eth.native_usdc());
    assert_eq!(call.value(), 0);
    assert_eq!(call.data().len(), 68);
    assert_eq!(&call.data()[..4], &SELECTOR_APPROVE);
    assert!(call.data()[4..16].iter().all(|byte| *byte == 0));
    assert_eq!(&call.data()[16..36], &spender().bytes());
    let mut expected_amount = [0u8; 32];
    expected_amount[24..32].copy_from_slice(&123_456_789u64.to_be_bytes());
    assert_eq!(&call.data()[36..68], &expected_amount);
    assert_ne!(&call.data()[36..68], &[0xff; 32]);
    assert_eq!(validate_call(eth, &call).into_result(), Ok(()));
}

#[test]
fn deposit_for_burn_calldata_matches_fixed_layout_and_route() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();
    let recipient = solana_recipient();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let max_fee = UsdcFee::new(10_000).unwrap();
    let call = BuildBurnTask::new()
        .run(BuildBurnInput {
            profile: eth,
            amount,
            recipient: recipient.clone(),
            max_fee,
            mode: BridgeMode::Standard,
        })
        .into_result()
        .unwrap();
    assert_eq!(call.to(), &eth.token_messenger_v2());
    assert_eq!(call.data().len(), 4 + 7 * 32);
    assert_eq!(&call.data()[..4], &SELECTOR_DEPOSIT_FOR_BURN);
    let expected_ata = match recipient.address() {
        uniclaviger_data::bridge::BridgeRecipientAddress::Solana(solana) => solana.ata().bytes(),
        _ => unreachable!(),
    };
    assert_eq!(
        &call.data()[4..36],
        &EvmU256::from_u64(100_000_000).to_be_bytes()
    );
    let mut domain = [0u8; 32];
    domain[28..32].copy_from_slice(&5u32.to_be_bytes());
    assert_eq!(&call.data()[36..68], &domain);
    assert_eq!(&call.data()[68..100], &expected_ata);
    assert!(call.data()[100..112].iter().all(|byte| *byte == 0));
    assert_eq!(&call.data()[112..132], &eth.native_usdc().bytes());
    assert_eq!(&call.data()[132..164], &[0u8; 32]);
    assert_eq!(
        &call.data()[164..196],
        &EvmU256::from_u64(10_000).to_be_bytes()
    );
    assert_eq!(
        &call.data()[196..228],
        &EvmU256::from_u64(2000).to_be_bytes()
    );
    assert_eq!(validate_call(eth, &call).into_result(), Ok(()));
    assert_eq!(
        validate_call(arb, &call).into_result(),
        Err(EvmError::WrongAsset)
    );

    let fast = BuildBurnTask::new()
        .run(BuildBurnInput {
            profile: eth,
            amount,
            recipient: recipient.clone(),
            max_fee,
            mode: BridgeMode::Fast,
        })
        .into_result()
        .unwrap();
    assert_eq!(
        &fast.data()[196..228],
        &EvmU256::from_u64(1000).to_be_bytes()
    );

    let arb_call = BuildBurnTask::new()
        .run(BuildBurnInput {
            profile: arb,
            amount,
            recipient: recipient.clone(),
            max_fee,
            mode: BridgeMode::Standard,
        })
        .into_result()
        .unwrap();
    assert!(arb_call.data()[112..132].ends_with(&arb.native_usdc().bytes()));
    assert_ne!(arb_call.data()[112..132], call.data()[112..132]);

    let evm_recipient = BridgeRecipient::evm(
        BridgeChain::ArbitrumOne,
        EvmAddress::parse("0x7777777777777777777777777777777777777777").unwrap(),
    )
    .unwrap();
    assert_eq!(
        BuildBurnTask::new()
            .run(BuildBurnInput {
                profile: eth,
                amount,
                recipient: evm_recipient,
                max_fee,
                mode: BridgeMode::Standard,
            })
            .into_result(),
        Err(EvmError::UnsupportedNetwork)
    );
    assert_eq!(
        BuildBurnTask::new()
            .run(BuildBurnInput {
                profile: eth,
                amount,
                recipient: recipient.clone(),
                max_fee: UsdcFee::new(100_000_000).unwrap(),
                mode: BridgeMode::Standard,
            })
            .into_result(),
        Err(EvmError::InvalidRequest)
    );
    let same_chain = BridgeRecipient::evm(
        BridgeChain::EthereumMainnet,
        EvmAddress::parse("0x8888888888888888888888888888888888888888").unwrap(),
    )
    .unwrap();
    assert_eq!(
        BuildBurnTask::new()
            .run(BuildBurnInput {
                profile: eth,
                amount,
                recipient: same_chain,
                max_fee,
                mode: BridgeMode::Standard,
            })
            .into_result(),
        Err(EvmError::UnsupportedNetwork)
    );
}

#[test]
fn receive_message_calldata_encodes_two_dynamic_bytes_arguments() {
    let eth = EvmProfile::ethereum_mainnet();
    let message = fixture_message("ethereum-mainnet->solana-mainnet-beta", "standard");
    let attestation = vec![0xab; 96];
    let call = BuildReceiveTask::new()
        .run(BuildReceiveInput {
            profile: eth,
            message: &message,
            attestation: &attestation,
        })
        .into_result()
        .unwrap();
    assert_eq!(call.to(), &eth.message_transmitter_v2());
    assert_eq!(&call.data()[..4], &SELECTOR_RECEIVE_MESSAGE);
    let args = &call.data()[4..];
    let first_offset = usize::try_from(
        EvmU256::from_be_bytes(args[0..32].try_into().unwrap())
            .as_u64()
            .unwrap(),
    )
    .unwrap();
    let second_offset = usize::try_from(
        EvmU256::from_be_bytes(args[32..64].try_into().unwrap())
            .as_u64()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first_offset, 64);
    let message_padded = (message.len() + 31) / 32 * 32;
    assert_eq!(second_offset, 64 + 32 + message_padded);
    let length = EvmU256::from_be_bytes(args[first_offset..first_offset + 32].try_into().unwrap())
        .as_u64()
        .unwrap() as usize;
    assert_eq!(length, message.len());
    assert_eq!(
        &args[first_offset + 32..first_offset + 32 + length],
        &message[..]
    );
    assert!(
        args[first_offset + 32 + length..second_offset]
            .iter()
            .all(|byte| *byte == 0)
    );
    let attestation_length =
        EvmU256::from_be_bytes(args[second_offset..second_offset + 32].try_into().unwrap())
            .as_u64()
            .unwrap() as usize;
    assert_eq!(attestation_length, attestation.len());
    assert_eq!(
        &args[second_offset + 32..second_offset + 32 + attestation_length],
        &attestation[..]
    );
    assert_eq!(validate_call(eth, &call).into_result(), Ok(()));

    assert_eq!(
        BuildReceiveTask::new()
            .run(BuildReceiveInput {
                profile: eth,
                message: &[],
                attestation: &attestation,
            })
            .into_result(),
        Err(EvmError::InvalidCalldata)
    );
    assert_eq!(
        BuildReceiveTask::new()
            .run(BuildReceiveInput {
                profile: eth,
                message: &message,
                attestation: &[],
            })
            .into_result(),
        Err(EvmError::InvalidCalldata)
    );
}

#[test]
fn validity_checks_reject_arbitrary_calls_and_infinite_or_wrong_asset_approvals() {
    let eth = EvmProfile::ethereum_mainnet();
    let signature = test_signature();

    let arbitrary = raw_signed_tx(1, [0xde; 20], &[0x01, 0x02, 0x03, 0x04], &signature);
    assert_eq!(
        verify_and_freeze_checked(eth, &arbitrary),
        Err(EvmError::UnsupportedCall)
    );

    let mut infinite = Vec::new();
    infinite.extend_from_slice(&SELECTOR_APPROVE);
    infinite.extend_from_slice(&[0u8; 12]);
    infinite.extend_from_slice(&spender().bytes());
    infinite.extend_from_slice(&[0xff; 32]);
    let infinite_tx = raw_signed_tx(1, [0xde; 20], &infinite, &signature);
    assert_eq!(
        verify_and_freeze_checked(eth, &infinite_tx),
        Err(EvmError::UnsupportedCall)
    );

    let mut approve_to_usdc = Vec::new();
    approve_to_usdc.extend_from_slice(&SELECTOR_APPROVE);
    approve_to_usdc.extend_from_slice(&[0u8; 12]);
    approve_to_usdc.extend_from_slice(&spender().bytes());
    approve_to_usdc.extend_from_slice(&EvmU256::from_u64(100_000_000).to_be_bytes());
    let mut usdc_bytes = [0u8; 20];
    usdc_bytes.copy_from_slice(&eth.native_usdc().bytes());
    assert!(
        verify_and_freeze_checked(
            eth,
            &raw_signed_tx(1, usdc_bytes, &approve_to_usdc, &signature)
        )
        .is_ok()
    );
    assert_eq!(
        verify_and_freeze_checked(eth, &raw_signed_tx(1, usdc_bytes, &infinite, &signature)),
        Err(EvmError::InfiniteApprovalNotAllowed)
    );

    let mut wrong_spender = approve_to_usdc.clone();
    wrong_spender[16..36].copy_from_slice(&[0x99; 20]);
    assert_eq!(
        verify_and_freeze_checked(
            eth,
            &raw_signed_tx(1, usdc_bytes, &wrong_spender, &signature)
        ),
        Err(EvmError::SpenderNotAllowed)
    );

    let mut wrong_target = [0u8; 20];
    wrong_target.copy_from_slice(&[0xde; 20]);
    assert_eq!(
        verify_and_freeze_checked(
            eth,
            &raw_signed_tx(1, wrong_target, &approve_to_usdc, &signature)
        ),
        Err(EvmError::UnsupportedCall)
    );
    assert_eq!(
        verify_and_freeze_checked(
            eth,
            &raw_signed_tx(42_161, usdc_bytes, &approve_to_usdc, &signature)
        ),
        Err(EvmError::ProfileMismatch)
    );
}

#[test]
fn local_signature_verification_checks_digest_key_and_role_address() {
    let public_key: [u8; 64] = decode_hex(
        "0x79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798\
         483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8",
    )
    .try_into()
    .unwrap();
    let digest = [0x11u8; 32];
    let signature: [u8; 65] = decode_hex(
        "0x72588cf4bc7fb52a68d5c81b83643a96a881acfd9359d268bf675c0173b46920\
         730ad9d25d7b8b4ca89f8b9017aac8546b0286d7da6c402f9aac175aba283ea71b",
    )
    .try_into()
    .unwrap();
    let hash = keccak256(&public_key);
    let address = EvmAddress::from_bytes(hash[12..32].try_into().unwrap()).unwrap();
    let outcome = VerifySignatureTask::new().run(VerifySignatureInput {
        expected_public_key: &public_key,
        expected_address: &address,
        digest,
        signature: &signature,
    });
    assert_eq!(outcome, VerifySignatureOutcome::Verified);
    assert_eq!(
        outcome.terminal_state(),
        uniclaviger_evm::verify_signature_flow::State::Verified
    );
    assert_eq!(outcome.into_result(), Ok(()));

    let mut wrong_digest = digest;
    wrong_digest[0] ^= 0xff;
    assert_eq!(
        VerifySignatureTask::new()
            .run(VerifySignatureInput {
                expected_public_key: &public_key,
                expected_address: &address,
                digest: wrong_digest,
                signature: &signature,
            })
            .into_result(),
        Err(EvmError::InvalidSignature)
    );

    let wrong_address = EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap();
    assert_eq!(
        VerifySignatureTask::new()
            .run(VerifySignatureInput {
                expected_public_key: &public_key,
                expected_address: &wrong_address,
                digest,
                signature: &signature,
            })
            .into_result(),
        Err(EvmError::InvalidSignature)
    );

    let mut wrong_public_key = public_key;
    wrong_public_key[0] ^= 0xff;
    assert_eq!(
        VerifySignatureTask::new()
            .run(VerifySignatureInput {
                expected_public_key: &wrong_public_key,
                expected_address: &address,
                digest,
                signature: &signature,
            })
            .into_result(),
        Err(EvmError::InvalidSignature)
    );

    let mut high_s = signature;
    high_s[32..64].copy_from_slice(&decode_hex(
        "0x8cf5262da28474b35760746fe85537aa4fac560ed4dc600c25264732160e029a",
    ));
    assert_eq!(
        VerifySignatureTask::new()
            .run(VerifySignatureInput {
                expected_public_key: &public_key,
                expected_address: &address,
                digest,
                signature: &high_s,
            })
            .into_result(),
        Err(EvmError::InvalidSignature)
    );

    let mut wrong_v = signature;
    wrong_v[64] = 26;
    assert_eq!(
        VerifySignatureTask::new()
            .run(VerifySignatureInput {
                expected_public_key: &public_key,
                expected_address: &address,
                digest,
                signature: &wrong_v,
            })
            .into_result(),
        Err(EvmError::InvalidSignature)
    );
}

#[test]
fn transaction_encoding_and_decoding_are_independently_invertible() {
    let eth = EvmProfile::ethereum_mainnet();
    let call = approval_call(eth, spender(), UsdcAmount::new(100_000_000).unwrap());
    let fee = EvmFeeQuote::new(30_000_000_000, 1_000_000_000).unwrap();
    let encoded = encode_from_quote(BridgeChain::EthereumMainnet, 7, &fee, 210_000, &call);
    let tx = encoded.transaction().clone();
    assert_eq!(tx.chain(), BridgeChain::EthereumMainnet);
    assert_eq!(tx.chain_id(), 1);
    assert_eq!(tx.nonce(), 7);
    assert_eq!(tx.max_priority_fee_per_gas(), 1_000_000_000);
    assert_eq!(tx.max_fee_per_gas(), 30_000_000_000);
    assert_eq!(tx.gas_limit(), 210_000);
    assert_eq!(tx.to(), &eth.native_usdc());
    assert_eq!(tx.value(), 0);
    assert_eq!(tx.data(), call.data());
    assert!(tx.access_list().is_empty());

    let unsigned = encoded.bytes().to_vec();
    assert_eq!(unsigned[0], 0x02);
    assert_eq!(encoded.signing_digest(), Some(keccak256(&unsigned)));
    assert_eq!(
        decode_transaction_checked(&unsigned),
        Ok(DecodedEvmTransaction::Unsigned(tx.clone()))
    );

    let mut signature = [0u8; 65];
    let mut r = [0u8; 32];
    r[31] = 0x11;
    signature[..32].copy_from_slice(&r);
    signature[32..64].copy_from_slice(&[0x88; 32]);
    signature[64] = 27;
    let signed_encoded = encode_signed_transaction_checked(&tx, &signature).unwrap();
    let signed = signed_encoded.bytes().to_vec();
    assert_eq!(
        decode_transaction_checked(&signed),
        Ok(DecodedEvmTransaction::Signed {
            transaction: tx.clone(),
            signature,
        })
    );
    let hash = keccak256(&signed);
    assert_eq!(
        decode_transaction_outcome(&signed).into_transaction_hash(),
        Ok(EvmTransactionHash::from_bytes(hash).unwrap())
    );
    assert_eq!(
        signed_encoded.transaction_hash(),
        Some(EvmTransactionHash::from_bytes(hash).unwrap())
    );
    assert_eq!(hash, keccak256(&signed));
    let signing_digest = encoded.signing_digest().unwrap();
    assert_ne!(hash, signing_digest);
    assert_eq!(
        verify_and_freeze_checked(eth, &signed).unwrap().signature(),
        signature
    );
    assert_eq!(
        verify_and_freeze_checked(EvmProfile::arbitrum_one(), &signed),
        Err(EvmError::ProfileMismatch)
    );

    let mut v28 = signature;
    v28[64] = 28;
    let signed_v28 = encode_signed_transaction_checked(&tx, &v28)
        .unwrap()
        .bytes()
        .to_vec();
    assert_ne!(signed_v28, signed);
    assert_eq!(
        decode_transaction_checked(&signed_v28),
        Ok(DecodedEvmTransaction::Signed {
            transaction: tx.clone(),
            signature: v28,
        })
    );

    for invalid_v in [0, 1, 26, 29, 255] {
        let mut bad = signature;
        bad[64] = invalid_v;
        assert_eq!(
            encode_signed_transaction_checked(&tx, &bad),
            Err(EvmError::InvalidSignature)
        );
    }
    let mut zero_r = signature;
    zero_r[..32].fill(0);
    assert_eq!(
        encode_signed_transaction_checked(&tx, &zero_r),
        Err(EvmError::InvalidSignature)
    );
    let mut zero_s = signature;
    zero_s[32..64].fill(0);
    assert_eq!(
        encode_signed_transaction_checked(&tx, &zero_s),
        Err(EvmError::InvalidSignature)
    );

    let mut trailing = signed.clone();
    trailing.push(0);
    assert_eq!(
        decode_transaction_checked(&trailing),
        Err(EvmError::DecodeFailed)
    );
    let mut truncated = signed.clone();
    truncated.pop();
    assert_eq!(
        decode_transaction_checked(&truncated),
        Err(EvmError::DecodeFailed)
    );
    let mut wrong_type = signed.clone();
    wrong_type[0] = 0x01;
    assert_eq!(
        decode_transaction_checked(&wrong_type),
        Err(EvmError::DecodeFailed)
    );
    assert_eq!(decode_transaction_checked(&[]), Err(EvmError::DecodeFailed));
    assert_eq!(
        verify_and_freeze_checked(eth, &unsigned),
        Err(EvmError::InvalidSignature)
    );
    assert_eq!(
        decode_transaction_outcome(&unsigned).into_transaction_hash(),
        Err(EvmError::InvalidSignature)
    );
}

#[test]
fn fee_quote_and_fee_bound_enforce_limits() {
    assert_eq!(EvmFeeQuote::new(0, 0), Err(EvmError::FeeUnavailable));
    assert_eq!(EvmFeeQuote::new(10, 11), Err(EvmError::FeeUnavailable));
    let quote = EvmFeeQuote::new(30, 10).unwrap();
    assert_eq!(quote.max_fee_per_gas(), 30);
    assert_eq!(quote.max_priority_fee_per_gas(), 10);
    assert_eq!(
        EvmFeeQuote::from_base_fee_and_priority(100, 10)
            .unwrap()
            .max_fee_per_gas(),
        210
    );
    assert_eq!(
        EvmFeeQuote::from_base_fee_and_priority(0, 10),
        Err(EvmError::FeeUnavailable)
    );
    assert_eq!(
        EvmFeeQuote::checked_base_fee(0),
        Err(EvmError::FeeUnavailable)
    );
    assert_eq!(
        EvmFeeQuote::checked_base_fee(1_000_000_000).unwrap(),
        1_000_000_000
    );
    assert_eq!(quote.estimated_total_fee_wei(21_000), Ok(630_000));
    assert_eq!(
        quote.estimated_total_fee_wei(0),
        Err(EvmError::FeeUnavailable)
    );

    let bound = EvmFeeBound::new(21_000, 30, 10, 630_000).unwrap();
    assert_eq!(bound.gas_limit(), 21_000);
    assert_eq!(bound.max_fee_per_gas(), 30);
    assert_eq!(bound.max_priority_fee_per_gas(), 10);
    assert_eq!(bound.max_total_fee_wei(), 630_000);
    assert_eq!(bound.total_fee_wei(), 630_000);
    assert_eq!(
        EvmFeeBound::new(21_000, 30, 10, 629_999),
        Err(EvmError::FeeBoundExceeded)
    );
    assert_eq!(
        EvmFeeBound::new(0, 30, 10, 630_000),
        Err(EvmError::FeeUnavailable)
    );
    assert_eq!(
        EvmFeeBound::new(21_000, 30, 31, 630_000),
        Err(EvmError::FeeUnavailable)
    );
    assert_eq!(
        EvmFeeQuote::new(30, 10).unwrap().bind(21_000, 629_999),
        Err(EvmError::FeeBoundExceeded)
    );
    assert_eq!(
        EvmFeeQuote::new(30, 10).unwrap().bind(21_000, 630_000),
        Ok(bound)
    );

    let eth = EvmProfile::ethereum_mainnet();
    let call = approval_call(eth, spender(), UsdcAmount::new(1).unwrap());
    let encoded = EncodeTransactionTask::new()
        .run(EncodeTransactionInput::FeeBound {
            chain: BridgeChain::EthereumMainnet,
            nonce: 3,
            bound: &bound,
            call: &call,
            access_list: Vec::new(),
        })
        .into_result()
        .unwrap();
    let tx = encoded.transaction();
    assert_eq!(tx.gas_limit(), 21_000);
    assert_eq!(tx.max_fee_per_gas(), 30);
    assert_eq!(tx.max_priority_fee_per_gas(), 10);
    assert_eq!(tx.nonce(), 3);
}

#[test]
fn task_reads_nonce_fee_and_gas_through_fixed_jsonrpc_methods() {
    let eth = EvmProfile::ethereum_mainnet();
    let endpoint = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();

    let transport = FakeTransport::ok(Value::String("0x1a".to_string()));
    let task = ReadNonceTask::new(&transport, eth, endpoint.clone()).unwrap();
    let outcome = task.run(&owner());
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.result, Some(26));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Decoded);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_getTransactionCount");
    assert_eq!(
        body["params"],
        serde_json::json!([owner().as_str(), "pending"])
    );

    let transport = FakeTransport::sequence(vec![
        serde_json::json!({"baseFeePerGas": "0x3b9aca00"}),
        Value::String("0x1a".to_string()),
    ]);
    let task = ReadFeeQuoteTask::new(&transport, eth, endpoint.clone()).unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    let quote = outcome.result.unwrap();
    assert_eq!(quote.max_fee_per_gas(), 2_000_000_026);
    assert_eq!(quote.max_priority_fee_per_gas(), 26);
    let requests = transport.requests();
    assert_eq!(requests.len(), 2);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_getBlockByNumber");
    assert_eq!(body["params"], serde_json::json!(["latest", false]));
    let body: Value = serde_json::from_str(&requests[1].body).unwrap();
    assert_eq!(body["method"], "eth_maxPriorityFeePerGas");
    assert_eq!(body["params"], serde_json::json!([]));

    // Arbitrum One may report a zero priority fee; maxFee still carries 2x
    // base-fee headroom so a following block's base fee cannot stale-reject it.
    let arb = EvmProfile::arbitrum_one();
    let arb_endpoint = resolve_endpoint(arb, arb.public_rpc_default()).unwrap();
    let transport = FakeTransport::sequence(vec![
        serde_json::json!({"baseFeePerGas": "0x1312d00"}),
        Value::String("0x0".to_string()),
    ]);
    let task = ReadFeeQuoteTask::new(&transport, arb, arb_endpoint).unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    let quote = outcome.result.unwrap();
    assert_eq!(quote.max_priority_fee_per_gas(), 0);
    assert_eq!(quote.max_fee_per_gas(), 40_000_000);

    let call = approval_call(eth, spender(), UsdcAmount::new(100_000_000).unwrap());
    let transport = FakeTransport::ok(Value::String("0x5208".to_string()));
    let task = EstimateGasTask::new(&transport, eth, endpoint).unwrap();
    let outcome = task.run(&owner(), &call);
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.result, Some(21_000));
    let body: Value = serde_json::from_str(&transport.requests()[0].body).unwrap();
    assert_eq!(body["method"], "eth_estimateGas");
    assert_eq!(body["params"][0]["from"], owner().as_str());
    assert_eq!(body["params"][0]["to"], eth.native_usdc().as_str());
    assert_eq!(body["params"][0]["value"], "0x0");
    assert_eq!(body["params"][0]["data"], encode_hex(call.data()));
}

#[test]
fn task_send_raw_transaction_verifies_local_hash_and_fixed_call() {
    let eth = EvmProfile::ethereum_mainnet();
    let call = approval_call(eth, spender(), UsdcAmount::new(100_000_000).unwrap());
    let fee = EvmFeeQuote::new(30, 10).unwrap();
    let tx = encode_from_quote(BridgeChain::EthereumMainnet, 0, &fee, 21_000, &call)
        .transaction()
        .clone();
    let signature = test_signature();
    let signed_encoded = encode_signed_transaction_checked(&tx, &signature).unwrap();
    let signed = signed_encoded.bytes().to_vec();
    let expected = signed_encoded.transaction_hash().unwrap();

    let transport = FakeTransport::ok(Value::String(expected.as_str().to_string()));
    let task = EvmTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.send_raw_transaction(&signed);
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.result, Some(expected.clone()));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Decoded);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_sendRawTransaction");
    assert_eq!(body["params"], serde_json::json!([encode_hex(&signed)]));

    let other_hash = EvmTransactionHash::parse(&format!("0x{}", "ab".repeat(32))).unwrap();
    let transport = FakeTransport::ok(Value::String(other_hash.as_str().to_string()));
    let task = EvmTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.send_raw_transaction(&signed);
    assert_eq!(outcome.error, Some(EvmError::TransactionMismatch));
    assert_eq!(outcome.result_class, EvmResultClass::Refused);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Decoded);

    let transport = FakeTransport::ok(Value::String(expected.as_str().to_string()));
    let arb_task = EvmTask::new(
        &transport,
        EvmProfile::arbitrum_one(),
        resolve_endpoint(
            EvmProfile::arbitrum_one(),
            EvmProfile::arbitrum_one().public_rpc_default(),
        )
        .unwrap(),
    )
    .unwrap();
    let outcome = arb_task.send_raw_transaction(&signed);
    assert_eq!(outcome.error, Some(EvmError::ProfileMismatch));
    assert_eq!(outcome.chain, BridgeChain::ArbitrumOne);
    assert_eq!(outcome.progress, EvmProgress::Accepted);
    assert!(transport.requests().is_empty());

    let arbitrary = raw_signed_tx(1, [0xde; 20], &[0x01, 0x02, 0x03, 0x04], &signature);
    let transport = FakeTransport::ok(Value::String(expected.as_str().to_string()));
    let task = EvmTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.send_raw_transaction(&arbitrary);
    assert_eq!(outcome.error, Some(EvmError::UnsupportedCall));
    assert!(transport.requests().is_empty());
}

#[test]
fn pending_nonce_read_is_single_request_and_encodes_unchanged() {
    let eth = EvmProfile::ethereum_mainnet();
    let endpoint = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();
    let transport = FakeTransport::ok(Value::String("0x1a".to_string()));
    let task = ReadNonceTask::new(&transport, eth, endpoint).unwrap();
    let outcome = task.run(&owner());
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    let nonce = outcome.result.unwrap();
    assert_eq!(nonce, 26);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 1);
    assert_eq!(body["method"], "eth_getTransactionCount");
    assert_eq!(
        body["params"],
        serde_json::json!([owner().as_str(), "pending"])
    );

    let call = approval_call(eth, spender(), UsdcAmount::new(100_000_000).unwrap());
    let fee = EvmFeeQuote::new(30_000_000_000, 1_000_000_000).unwrap();
    let encoded = encode_from_quote(BridgeChain::EthereumMainnet, nonce, &fee, 210_000, &call);
    let tx = encoded.transaction();
    assert_eq!(tx.nonce(), 26);
    let unsigned = encoded.bytes().to_vec();
    assert_eq!(unsigned[0], 0x02);
    match decode_transaction_checked(&unsigned).unwrap() {
        DecodedEvmTransaction::Unsigned(decoded) => {
            assert_eq!(&decoded, tx);
            assert_eq!(decoded.nonce(), 26);
        }
        other => panic!("expected unsigned EVM transaction, got {other:?}"),
    }
    assert_eq!(encoded.signing_digest(), Some(keccak256(&unsigned)));
}
