#![allow(dead_code)]
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use ed25519_dalek::{Signer as _, SigningKey};
use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{
    BridgeError, BridgeErrorCode, BridgeStage, BridgeTransferId, BridgeWriteStep,
};
use uniclaviger_data::signer::{
    EvmAddress as SignerEvmAddress, EvmPublicKey, EvmSignature, SIGNER_PROTOCOL_VERSION_V2,
    SignMessageRequestV2, SignatureScheme, SignedMessageV2, SignerAllocateEventAccountRequest,
    SignerCapability, SignerChain, SignerEventAccountAllocation, SignerEventAccountCapability,
    SignerEventAccountHandle, SignerEventAccountRetirement, SignerEventAccountSignature,
    SignerKeySlot, SignerProtocolError, SignerProvider, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSignature, SignerSlotIdentity, SignerSlotPublicIdentity,
    SignerState,
};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey};
use uniclaviger_host::host::bridge::BridgeSignerPort;

fn berr(code: BridgeErrorCode) -> BridgeError {
    BridgeError::new(code, BridgeStage::Sign, false, "fake signer refused")
        .expect("static fake signer error")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeSignerMode {
    Normal,
    Locked,
    Denied,
    WrongSignature,
    WrongIdentityKey,
    WrongSignerPublicKey,
    EventDenied,
    EventWrongSignature,
    EventBindingMismatch,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FakeSignerStats {
    pub identity_calls: usize,
    pub sign_calls: usize,
    pub solana_sign_calls: usize,
    pub evm_sign_calls: usize,
    pub event_allocate_calls: usize,
    pub event_sign_calls: usize,
    pub event_retire_calls: usize,
    pub event_wipe_calls: usize,
}

#[derive(Clone)]
pub struct FakeSigner {
    state: Rc<RefCell<FakeSignerState>>,
}

struct FakeEventAccount {
    key: Option<SigningKey>,
    public: [u8; 32],
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    expires_at_ms: u64,
    bound_digest: Option<MessageDigest>,
    retired: bool,
}

struct FakeSignerState {
    event_keys: BTreeMap<String, FakeEventAccount>,
    event_counter: u64,
    last_event_public: Option<[u8; 32]>,
    last_event_secret_hex: Option<String>,
    evm_secret: [u8; 32],
    evm_public: [u8; 64],
    evm_address: [u8; 20],
    other_public: [u8; 64],
    other_address: [u8; 20],
    solana_key: SigningKey,
    solana_wallet: [u8; 32],
    other_key: SigningKey,
    other_wallet: [u8; 32],
    mode: FakeSignerMode,
    stats: FakeSignerStats,
}

impl FakeSigner {
    pub fn new() -> Self {
        let mut seed = [0u8; 32];
        seed[31] = 1;
        let mut secret_material = Sha256::digest(b"uniclaviger-bridge-fake-evm-signer");
        let mut secret = [0u8; 32];
        secret.copy_from_slice(&secret_material);
        let evm_secret = reduce_scalar(secret);
        let evm_public = public_key_from_secret(evm_secret);
        let evm_address = address_from_public(&evm_public);
        let other_material = Sha256::digest(b"uniclaviger-bridge-fake-evm-other");
        let mut other = [0u8; 32];
        other.copy_from_slice(&other_material);
        let other_public = public_key_from_secret(reduce_scalar(other));
        let other_address = address_from_public(&other_public);
        let solana_key = SigningKey::from_bytes(&[7u8; 32]);
        let solana_wallet = solana_key.verifying_key().to_bytes();
        let other_key = SigningKey::from_bytes(&[8u8; 32]);
        let other_wallet = other_key.verifying_key().to_bytes();
        Self {
            state: Rc::new(RefCell::new(FakeSignerState {
                event_keys: BTreeMap::new(),
                event_counter: 0,
                last_event_public: None,
                last_event_secret_hex: None,
                evm_secret,
                evm_public,
                evm_address,
                other_public,
                other_address,
                solana_key,
                solana_wallet,
                other_key,
                other_wallet,
                mode: FakeSignerMode::Normal,
                stats: FakeSignerStats::default(),
            })),
        }
    }
    pub fn with_mode(mode: FakeSignerMode) -> Self {
        let signer = Self::new();
        signer.set_mode(mode);
        signer
    }
    pub fn set_mode(&self, mode: FakeSignerMode) {
        self.state.borrow_mut().mode = mode;
    }
    pub fn stats(&self) -> FakeSignerStats {
        self.state.borrow().stats.clone()
    }
    pub fn solana_wallet(&self) -> uniclaviger_data::shapes::WalletAddress {
        uniclaviger_data::shapes::WalletAddress::from_bytes(self.state.borrow().solana_wallet)
    }
    pub fn other_solana_wallet(&self) -> uniclaviger_data::shapes::WalletAddress {
        uniclaviger_data::shapes::WalletAddress::from_bytes(self.state.borrow().other_wallet)
    }
    pub fn last_event_public_key(&self) -> Option<uniclaviger_data::shapes::WalletAddress> {
        self.state
            .borrow()
            .last_event_public
            .map(uniclaviger_data::shapes::WalletAddress::from_bytes)
    }
    pub fn last_event_secret_hex(&self) -> Option<String> {
        self.state.borrow().last_event_secret_hex.clone()
    }
    pub fn evm_address(&self) -> uniclaviger_data::bridge::EvmAddress {
        uniclaviger_data::bridge::EvmAddress::from_bytes(self.state.borrow().evm_address).unwrap()
    }
    pub fn evm_public_key(&self) -> EvmPublicKey {
        EvmPublicKey::from_bytes(self.state.borrow().evm_public).unwrap()
    }
    pub fn assert_zero_contact(&self) {
        let stats = self.stats();
        assert_eq!(
            stats.identity_calls, 0,
            "zero signer identity contact required"
        );
        assert_eq!(stats.sign_calls, 0, "zero signer sign requests required");
        assert_eq!(
            stats.event_allocate_calls, 0,
            "zero event account capability allocations required"
        );
        assert_eq!(
            stats.event_sign_calls, 0,
            "zero event account sign requests required"
        );
        assert_eq!(
            stats.event_retire_calls, 0,
            "zero event account retirements required"
        );
    }
}

impl Default for FakeSigner {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeSignerPort for FakeSigner {
    fn slot_identity(&mut self, slot: SignerKeySlot) -> Result<SignerSlotIdentity, BridgeError> {
        let mut state = self.state.borrow_mut();
        state.stats.identity_calls += 1;
        if state.mode == FakeSignerMode::Locked {
            return Err(berr(BridgeErrorCode::SignerLocked));
        }
        let unlock = if state.mode == FakeSignerMode::Locked {
            SignerState::Locked
        } else {
            SignerState::Unlocked
        };
        match slot {
            SignerKeySlot::EvmEcdsa => {
                let (public, address) = if state.mode == FakeSignerMode::WrongIdentityKey {
                    (state.other_public, state.other_address)
                } else {
                    (state.evm_public, state.evm_address)
                };
                Ok(SignerSlotIdentity::evm_ecdsa(
                    EvmPublicKey::from_bytes(public).unwrap(),
                    SignerEvmAddress::from_bytes(address).unwrap(),
                    unlock,
                ))
            }
            SignerKeySlot::SolanaEd25519 => {
                let wallet = if state.mode == FakeSignerMode::WrongIdentityKey {
                    state.other_wallet
                } else {
                    state.solana_wallet
                };
                Ok(SignerSlotIdentity::solana_ed25519(
                    SignerPublicKey::from_bytes(wallet),
                    unlock,
                ))
            }
        }
    }

    fn sign_message_v2(
        &mut self,
        request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, BridgeError> {
        let mut state = self.state.borrow_mut();
        state.stats.sign_calls += 1;
        match state.mode {
            FakeSignerMode::Locked => return Err(berr(BridgeErrorCode::SignerLocked)),
            FakeSignerMode::Denied => return Err(berr(BridgeErrorCode::SignerDenied)),
            _ => {}
        }
        let expected = request.expected_public_identity().clone();
        match request.scheme() {
            SignatureScheme::EvmEcdsa => {
                state.stats.evm_sign_calls += 1;
                let SignerSlotPublicIdentity::EvmEcdsa {
                    public_key,
                    address,
                } = &expected
                else {
                    return Err(BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer expected EVM identity",
                    )
                    .unwrap());
                };
                if public_key.bytes() != state.evm_public {
                    return Err(BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer EVM identity mismatch",
                    )
                    .unwrap());
                }
                let mut digest = request.message_digest().bytes();
                if state.mode == FakeSignerMode::WrongSignature {
                    digest[0] ^= 0xff;
                }
                let signature_bytes = sign_digest(&state.evm_secret, &digest, state.evm_public);
                let signature = EvmSignature::from_bytes(signature_bytes).map_err(|_| {
                    BridgeError::new(
                        BridgeErrorCode::InvalidSignature,
                        BridgeStage::Sign,
                        false,
                        "fake signer EVM signature invalid",
                    )
                    .unwrap()
                })?;
                let returned_identity = if state.mode == FakeSignerMode::WrongSignerPublicKey {
                    SignerSlotPublicIdentity::evm_ecdsa(
                        EvmPublicKey::from_bytes(state.other_public).unwrap(),
                        address.clone(),
                    )
                } else {
                    expected
                };
                SignedMessageV2::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    request.request_id().clone(),
                    request.message_digest(),
                    SignatureScheme::EvmEcdsa,
                    request.chain(),
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    returned_identity,
                    SignerSignature::EvmEcdsa(signature),
                )
                .map_err(|_| {
                    BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer EVM reply invalid",
                    )
                    .unwrap()
                })
            }
            SignatureScheme::Ed25519 => {
                state.stats.solana_sign_calls += 1;
                let SignerSlotPublicIdentity::SolanaEd25519 { public_key } = &expected else {
                    return Err(BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer expected Solana identity",
                    )
                    .unwrap());
                };
                let signing_key = if public_key.bytes() == state.solana_wallet {
                    state.solana_key.clone()
                } else {
                    return Err(BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer has no key for the requested Solana identity",
                    )
                    .unwrap());
                };
                let bytes_to_sign = if state.mode == FakeSignerMode::WrongSignature {
                    b"wrong-bridge-signing-bytes".as_slice()
                } else {
                    request.message_bytes()
                };
                let signature =
                    SignatureBytes::from_bytes(signing_key.sign(bytes_to_sign).to_bytes());
                let returned_key = if state.mode == FakeSignerMode::WrongSignerPublicKey {
                    SignerPublicKey::from_bytes(state.other_wallet)
                } else {
                    SignerPublicKey::from_bytes(state.solana_wallet)
                };
                SignedMessageV2::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    request.request_id().clone(),
                    request.message_digest(),
                    SignatureScheme::Ed25519,
                    SignerChain::SolanaMainnetBeta,
                    SignerKeySlot::SolanaEd25519,
                    SignerCapability::SolanaEd25519,
                    SignerSlotPublicIdentity::solana_ed25519(returned_key),
                    SignerSignature::Ed25519(signature),
                )
                .map_err(|_| {
                    BridgeError::new(
                        BridgeErrorCode::SignerIdentityMismatch,
                        BridgeStage::Sign,
                        false,
                        "fake signer Solana reply invalid",
                    )
                    .unwrap()
                })
            }
        }
    }

    fn allocate_event_account(
        &mut self,
        request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, BridgeError> {
        let mut state = self.state.borrow_mut();
        state.stats.event_allocate_calls += 1;
        if matches!(
            state.mode,
            FakeSignerMode::Denied | FakeSignerMode::EventDenied | FakeSignerMode::Locked
        ) {
            return Err(berr(BridgeErrorCode::SignerDenied));
        }
        state.event_counter += 1;
        let handle_text = format!("event-fake-{:032x}", state.event_counter);
        let handle = SignerEventAccountHandle::parse(&handle_text).map_err(|_| {
            BridgeError::new(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Sign,
                false,
                "fake signer handle invalid",
            )
            .unwrap()
        })?;
        let seed = Sha256::digest(format!("fake-event-key-{handle_text}").as_bytes());
        let seed: [u8; 32] = seed.into();
        let signing_key = SigningKey::from_bytes(&seed);
        let public = signing_key.verifying_key().to_bytes();
        let secret_hex = seed.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let expires_at_ms = uniclaviger_data::signer::SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS;
        state.event_keys.insert(
            handle_text,
            FakeEventAccount {
                key: Some(signing_key),
                public,
                transfer_id: request.transfer_id().clone(),
                step: request.step(),
                chain: request.chain(),
                capability: request.capability(),
                expires_at_ms,
                bound_digest: None,
                retired: false,
            },
        );
        state.last_event_public = Some(public);
        state.last_event_secret_hex = Some(secret_hex);
        SignerEventAccountAllocation::new(
            SIGNER_PROTOCOL_VERSION_V2,
            handle,
            request.transfer_id().clone(),
            request.step(),
            request.chain(),
            request.capability(),
            SignerPublicKey::from_bytes(public),
            expires_at_ms,
        )
        .map_err(|_| {
            BridgeError::new(
                BridgeErrorCode::SignerDenied,
                BridgeStage::Sign,
                false,
                "fake signer allocation invalid",
            )
            .unwrap()
        })
    }

    fn sign_event_account_digest(
        &mut self,
        request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, BridgeError> {
        let mut state = self.state.borrow_mut();
        state.stats.event_sign_calls += 1;
        state.stats.sign_calls += 1;
        if matches!(
            state.mode,
            FakeSignerMode::Denied | FakeSignerMode::EventDenied | FakeSignerMode::Locked
        ) {
            return Err(berr(BridgeErrorCode::SignerDenied));
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&digest);
        if request.message_digest().bytes() != expected {
            return Err(berr(BridgeErrorCode::InvalidInput));
        }
        let key = request.handle().as_str().to_string();
        let mode = state.mode;
        let (signing_key, public_key, expires_at_ms) = {
            let Some(entry) = state.event_keys.get_mut(&key) else {
                return Err(berr(BridgeErrorCode::SignerDenied));
            };
            if entry.transfer_id != *request.transfer_id()
                || entry.step != request.step()
                || entry.chain != request.chain()
                || entry.capability != request.capability()
                || entry.public != request.event_public_key().bytes()
            {
                return Err(berr(BridgeErrorCode::SignerIdentityMismatch));
            }
            if entry.retired || entry.key.is_none() {
                return Err(berr(BridgeErrorCode::SignerDenied));
            }
            if let Some(bound) = entry.bound_digest
                && bound != request.message_digest()
            {
                return Err(berr(BridgeErrorCode::SignerIdentityMismatch));
            }
            entry.bound_digest = Some(request.message_digest());
            let Some(signing_key) = entry.key.take() else {
                return Err(berr(BridgeErrorCode::SignerDenied));
            };
            (
                signing_key,
                SignerPublicKey::from_bytes(entry.public),
                entry.expires_at_ms,
            )
        };
        state.stats.event_wipe_calls += 1;
        let bytes = if mode == FakeSignerMode::EventWrongSignature {
            b"wrong-event-signing-bytes".as_slice()
        } else {
            request.message_bytes()
        };
        let signature = SignatureBytes::from_bytes(signing_key.sign(bytes).to_bytes());
        let public = public_key;
        let returned_transfer = if mode == FakeSignerMode::EventBindingMismatch {
            BridgeTransferId::parse("bridge-wrong-transfer").unwrap()
        } else {
            request.transfer_id().clone()
        };
        SignerEventAccountSignature::new(
            SIGNER_PROTOCOL_VERSION_V2,
            request.request_id().clone(),
            request.handle().clone(),
            returned_transfer,
            request.step(),
            request.chain(),
            request.capability(),
            public,
            request.message_digest(),
            signature,
            expires_at_ms,
        )
        .map_err(|_| {
            BridgeError::new(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Sign,
                false,
                "fake signer event reply invalid",
            )
            .unwrap()
        })
    }

    fn retire_event_account(
        &mut self,
        request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, BridgeError> {
        let mut state = self.state.borrow_mut();
        state.stats.event_retire_calls += 1;
        if matches!(
            state.mode,
            FakeSignerMode::Denied | FakeSignerMode::EventDenied | FakeSignerMode::Locked
        ) {
            return Err(berr(BridgeErrorCode::SignerDenied));
        }
        let key = request.handle().as_str().to_string();
        let (wiped, public) = {
            let Some(entry) = state.event_keys.get_mut(&key) else {
                return Err(berr(BridgeErrorCode::SignerDenied));
            };
            if entry.transfer_id != *request.transfer_id()
                || entry.step != request.step()
                || entry.chain != request.chain()
                || entry.capability != request.capability()
                || entry.public != request.event_public_key().bytes()
            {
                return Err(berr(BridgeErrorCode::SignerIdentityMismatch));
            }
            let wiped = entry.key.take().is_some();
            entry.retired = true;
            (wiped, SignerPublicKey::from_bytes(entry.public))
        };
        if wiped {
            state.stats.event_wipe_calls += 1;
        }
        SignerEventAccountRetirement::new(
            SIGNER_PROTOCOL_VERSION_V2,
            request.handle().clone(),
            request.transfer_id().clone(),
            request.step(),
            request.chain(),
            request.capability(),
            public,
            true,
        )
        .map_err(|_| {
            BridgeError::new(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Sign,
                false,
                "fake signer event retirement invalid",
            )
            .unwrap()
        })
    }
}

// ---- secp256k1 test signing math ----

#[derive(Clone, Copy, PartialEq, Eq)]
struct U256([u64; 4]);

fn field_p() -> U256 {
    let mut bytes = [0xffu8; 32];
    bytes[27] = 0xfe;
    bytes[30] = 0xfc;
    bytes[31] = 0x2f;
    U256::from_be(&bytes)
}
fn order_n() -> U256 {
    let bytes: [u8; 32] = [
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xfe, 0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36,
        0x41, 0x41,
    ];
    U256::from_be(&bytes)
}
impl U256 {
    fn zero() -> Self {
        Self([0; 4])
    }
    fn one() -> Self {
        Self([1, 0, 0, 0])
    }
    fn from_be(bytes: &[u8; 32]) -> Self {
        let mut limbs = [0u64; 4];
        for index in 0..4 {
            let start = 24 - index * 8;
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[start..start + 8]);
            limbs[index] = u64::from_be_bytes(chunk);
        }
        Self(limbs)
    }
    fn to_be(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for index in 0..4 {
            let start = 24 - index * 8;
            out[start..start + 8].copy_from_slice(&self.0[index].to_be_bytes());
        }
        out
    }
    fn bit(self, index: usize) -> bool {
        (self.0[index / 64] >> (index % 64)) & 1 == 1
    }
    fn is_zero(self) -> bool {
        self.0 == [0; 4]
    }
}
fn cmp(a: U256, b: U256) -> std::cmp::Ordering {
    for index in (0..4).rev() {
        match a.0[index].cmp(&b.0[index]) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}
fn add_raw(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut carry = 0u128;
    for index in 0..4 {
        let sum = u128::from(a.0[index]) + u128::from(b.0[index]) + carry;
        out[index] = sum as u64;
        carry = sum >> 64;
    }
    (U256(out), carry as u64)
}
fn sub_raw(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for index in 0..4 {
        let lhs = u128::from(a.0[index]);
        let rhs = u128::from(b.0[index]) + borrow;
        if lhs >= rhs {
            out[index] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[index] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
    (U256(out), borrow as u64)
}
fn add_mod(a: U256, b: U256, m: U256) -> U256 {
    let (sum, carry) = add_raw(a, b);
    if carry > 0 || cmp(sum, m) != std::cmp::Ordering::Less {
        sub_raw(sum, m).0
    } else {
        sum
    }
}
fn sub_mod(a: U256, b: U256, m: U256) -> U256 {
    let (diff, borrow) = sub_raw(a, b);
    if borrow > 0 { add_raw(diff, m).0 } else { diff }
}
fn mul_mod(a: U256, b: U256, m: U256) -> U256 {
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let term = u128::from(a.0[i]) * u128::from(b.0[j]) + u128::from(prod[i + j]) + carry;
            prod[i + j] = term as u64;
            carry = term >> 64;
        }
        let mut index = i + 4;
        while carry != 0 && index < 8 {
            let sum = u128::from(prod[index]) + carry;
            prod[index] = sum as u64;
            carry = sum >> 64;
            index += 1;
        }
    }
    let mut rem = U256::zero();
    for bit in (0..512).rev() {
        let incoming = (prod[bit / 64] >> (bit % 64)) & 1;
        let mut shifted = [0u64; 4];
        let mut carry = incoming;
        for (index, slot) in shifted.iter_mut().enumerate() {
            *slot = (rem.0[index] << 1) | carry;
            carry = rem.0[index] >> 63;
        }
        let shifted = U256(shifted);
        rem = if carry > 0 || cmp(shifted, m) != std::cmp::Ordering::Less {
            sub_raw(shifted, m).0
        } else {
            shifted
        };
    }
    rem
}
fn pow_mod(base: U256, exponent: U256, m: U256) -> U256 {
    let mut result = U256::one();
    let mut current = base;
    for bit in 0..256 {
        if exponent.bit(bit) {
            result = mul_mod(result, current, m);
        }
        current = mul_mod(current, current, m);
    }
    result
}
fn inv_mod(value: U256, m: U256) -> U256 {
    let two = U256([2, 0, 0, 0]);
    pow_mod(value, sub_raw(m, two).0, m)
}
fn reduce_scalar(mut bytes: [u8; 32]) -> [u8; 32] {
    let n = order_n();
    let mut value = U256::from_be(&bytes);
    while cmp(value, n) != std::cmp::Ordering::Less || value.is_zero() {
        value = sub_raw(value, n).0;
        if value.is_zero() {
            bytes[31] = 1;
            value = U256::from_be(&bytes);
        }
    }
    value.to_be()
}
#[derive(Clone, Copy)]
struct Point {
    x: U256,
    y: U256,
    z: U256,
}
fn gen_point() -> Point {
    let gx: [u8; 32] = [
        0x79, 0xbe, 0x66, 0x7e, 0xf9, 0xdc, 0xbb, 0xac, 0x55, 0xa0, 0x62, 0x95, 0xce, 0x87, 0x0b,
        0x07, 0x02, 0x9b, 0xfc, 0xdb, 0x2d, 0xce, 0x28, 0xd9, 0x59, 0xf2, 0x81, 0x5b, 0x16, 0xf8,
        0x17, 0x98,
    ];
    let gy: [u8; 32] = [
        0x48, 0x3a, 0xda, 0x77, 0x26, 0xa3, 0xc4, 0x65, 0x5d, 0xa4, 0xfb, 0xfc, 0x0e, 0x11, 0x08,
        0xa8, 0xfd, 0x17, 0xb4, 0x48, 0xa6, 0x85, 0x54, 0x19, 0x9c, 0x47, 0xd0, 0x8f, 0xfb, 0x10,
        0xd4, 0xb8,
    ];
    Point {
        x: U256::from_be(&gx),
        y: U256::from_be(&gy),
        z: U256::one(),
    }
}
fn double_point(p: Point, m: U256) -> Point {
    if p.z.is_zero() || p.y.is_zero() {
        return Point {
            x: U256::zero(),
            y: U256::one(),
            z: U256::zero(),
        };
    }
    let a = mul_mod(p.x, p.x, m);
    let b = mul_mod(p.y, p.y, m);
    let c = mul_mod(b, b, m);
    let xb = add_mod(p.x, b, m);
    let d_raw = mul_mod(xb, xb, m);
    let d = add_mod(
        sub_mod(sub_mod(d_raw, a, m), c, m),
        sub_mod(sub_mod(d_raw, a, m), c, m),
        m,
    );
    let e = add_mod(add_mod(a, a, m), a, m);
    let f = mul_mod(e, e, m);
    let x3 = sub_mod(f, add_mod(d, d, m), m);
    let c2 = add_mod(c, c, m);
    let c4 = add_mod(c2, c2, m);
    let c8 = add_mod(c4, c4, m);
    let y3 = sub_mod(mul_mod(e, sub_mod(d, x3, m), m), c8, m);
    let yz = mul_mod(p.y, p.z, m);
    Point {
        x: x3,
        y: y3,
        z: add_mod(yz, yz, m),
    }
}
fn add_point(p: Point, q: Point, m: U256) -> Point {
    if p.z.is_zero() {
        return q;
    }
    if q.z.is_zero() {
        return p;
    }
    let z1z1 = mul_mod(p.z, p.z, m);
    let z2z2 = mul_mod(q.z, q.z, m);
    let u1 = mul_mod(p.x, z2z2, m);
    let u2 = mul_mod(q.x, z1z1, m);
    let s1 = mul_mod(mul_mod(p.y, q.z, m), z2z2, m);
    let s2 = mul_mod(mul_mod(q.y, p.z, m), z1z1, m);
    if u1 == u2 {
        if s1 == s2 {
            return double_point(p, m);
        }
        return Point {
            x: U256::zero(),
            y: U256::one(),
            z: U256::zero(),
        };
    }
    let h = sub_mod(u2, u1, m);
    let h2 = add_mod(h, h, m);
    let i = mul_mod(h2, h2, m);
    let j = mul_mod(h, i, m);
    let r = add_mod(sub_mod(s2, s1, m), sub_mod(s2, s1, m), m);
    let v = mul_mod(u1, i, m);
    let r2 = mul_mod(r, r, m);
    let x3 = sub_mod(sub_mod(r2, j, m), add_mod(v, v, m), m);
    let s1j = mul_mod(s1, j, m);
    let y3 = sub_mod(mul_mod(r, sub_mod(v, x3, m), m), add_mod(s1j, s1j, m), m);
    let hz = mul_mod(h, mul_mod(p.z, q.z, m), m);
    Point {
        x: x3,
        y: y3,
        z: add_mod(hz, hz, m),
    }
}
fn mul_point(scalar: U256, point: Point, m: U256) -> Point {
    let mut acc = Point {
        x: U256::zero(),
        y: U256::one(),
        z: U256::zero(),
    };
    for bit in (0..256).rev() {
        acc = double_point(acc, m);
        if scalar.bit(bit) {
            acc = add_point(acc, point, m);
        }
    }
    acc
}
fn affine(point: Point, m: U256) -> (U256, U256) {
    let zinv = inv_mod(point.z, m);
    let zinv2 = mul_mod(zinv, zinv, m);
    let zinv3 = mul_mod(zinv2, zinv, m);
    (mul_mod(point.x, zinv2, m), mul_mod(point.y, zinv3, m))
}
fn public_key_from_secret(secret: [u8; 32]) -> [u8; 64] {
    let p = field_p();
    let point = mul_point(U256::from_be(&secret), gen_point(), p);
    let (x, y) = affine(point, p);
    let mut out = [0u8; 64];
    out[..32].copy_from_slice(&x.to_be());
    out[32..].copy_from_slice(&y.to_be());
    out
}
fn address_from_public(public: &[u8; 64]) -> [u8; 20] {
    let hash = uniclaviger_evm::keccak256(public);
    let mut out = [0u8; 20];
    out.copy_from_slice(&hash[12..32]);
    out
}
fn sign_digest(secret: &[u8; 32], digest: &[u8; 32], _public: [u8; 64]) -> [u8; 65] {
    let p = field_p();
    let n = order_n();
    let d = U256::from_be(secret);
    let z = U256::from_be(digest);
    let mut k_material = Sha256::new();
    k_material.update(secret);
    k_material.update(digest);
    let k_hash = k_material.finalize();
    let mut k_bytes = [0u8; 32];
    k_bytes.copy_from_slice(&k_hash);
    let k_val = U256::from_be(&reduce_scalar(k_bytes));
    let k_point = mul_point(k_val, gen_point(), p);
    let (rx, ry) = affine(k_point, p);
    let r_val = if cmp(rx, n) != std::cmp::Ordering::Less {
        sub_raw(rx, n).0
    } else {
        rx
    };
    let k_inv = inv_mod(k_val, n);
    let mut s_val = mul_mod(k_inv, add_mod(z, mul_mod(r_val, d, n), n), n);
    let half_n = {
        let mut limbs = n.0;
        let mut carry = 0u64;
        for index in (0..4).rev() {
            let next = limbs[index] << 63;
            limbs[index] = (limbs[index] >> 1) | carry;
            carry = next;
        }
        U256(limbs)
    };
    let mut parity = (ry.to_be()[31] & 1) as u8;
    if cmp(s_val, half_n) == std::cmp::Ordering::Greater {
        s_val = sub_raw(n, s_val).0;
        parity ^= 1;
    }
    let mut out = [0u8; 65];
    out[..32].copy_from_slice(&r_val.to_be());
    out[32..64].copy_from_slice(&s_val.to_be());
    out[64] = 27 + parity;
    out
}

pub fn evm_message_digest_for_test(digest: &MessageDigest) -> MessageDigest {
    *digest
}
