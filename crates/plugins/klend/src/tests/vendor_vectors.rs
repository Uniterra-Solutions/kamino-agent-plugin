//! Offline fixed vectors and property/roundtrip checks derived from the
//! vendored KLend release/v1.28.1 seed and account-layout logic.

use kamino_agent_data::shapes::WalletAddress;
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;

use crate::collateral::{
    ReservePdaScheme, derive_lending_market_authority, derive_referrer_token_state,
    derive_reserve_pdas, derive_user_metadata_pda, derive_vanilla_obligation_pda,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::fixed::{
    FixedPointError, SCALE_SF, ScaledFactor, WideUint, accrue_borrow_sf, bps_to_sf,
    collateral_to_liquidity_atoms, collateral_to_liquidity_ceil_atoms, liquidity_sf,
    mul_div_ceil_u128, mul_div_u128, percent_to_sf, sf_div, sf_div_ceil, sf_mul, sf_mul_int,
    sf_mul_int_ratio, sf_mul_int_ratio_ceil, sf_to_bps_rounded, sf_to_ceil_u64, sf_to_floor_u64,
    sf_to_percent_rounded, sf_to_round_u64,
};
use crate::layout::{
    DecodeError, MARKET_DATA_LEN, MARKET_DISCRIMINATOR, OBLIGATION_DATA_LEN,
    OBLIGATION_DISCRIMINATOR, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR, USER_METADATA_DATA_LEN,
    USER_METADATA_DISCRIMINATOR, decode_market, decode_obligation, decode_reserve,
    decode_user_metadata,
};

// Public keys are stored as 32-byte arrays to keep long base58 strings out of source.
const KLEND_PROGRAM_ID: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
const MARKET_7U3: [u8; 32] = [
    102, 122, 232, 212, 88, 85, 169, 117, 80, 83, 73, 44, 128, 74, 30, 112, 209, 0, 88, 25, 168,
    58, 43, 226, 118, 155, 25, 13, 13, 45, 225, 18,
];
const MARKET_BTU: [u8; 32] = [
    161, 224, 109, 10, 151, 209, 247, 171, 194, 116, 125, 246, 143, 82, 223, 195, 151, 158, 50,
    224, 117, 144, 88, 6, 177, 45, 167, 188, 168, 29, 14, 115,
];
const USDC_MINT: [u8; 32] = [
    198, 250, 122, 243, 190, 219, 173, 58, 61, 101, 243, 106, 171, 201, 116, 49, 177, 187, 228,
    194, 210, 246, 224, 228, 124, 166, 2, 3, 69, 47, 93, 97,
];
const CBTC_MINT: [u8; 32] = [
    9, 30, 115, 209, 122, 85, 38, 212, 72, 229, 137, 174, 165, 175, 231, 194, 44, 214, 28, 91, 102,
    168, 106, 66, 122, 178, 98, 48, 149, 20, 229, 92,
];
const RESERVE_D6Q6: [u8; 32] = [
    179, 202, 137, 111, 221, 158, 115, 25, 162, 110, 6, 205, 249, 173, 95, 238, 78, 35, 242, 73,
    187, 64, 103, 200, 157, 91, 96, 42, 205, 34, 224, 108,
];
const RESERVE_37JK: [u8; 32] = [
    31, 84, 235, 108, 47, 131, 241, 32, 136, 195, 50, 125, 224, 34, 111, 159, 246, 148, 116, 94,
    203, 230, 91, 143, 113, 203, 122, 251, 23, 35, 194, 132,
];
const RESERVE_5RVX: [u8; 32] = [
    72, 56, 185, 111, 45, 251, 121, 163, 129, 60, 143, 175, 116, 95, 92, 111, 71, 239, 60, 142, 94,
    190, 187, 22, 186, 165, 250, 106, 51, 151, 100, 0,
];
const WALLET_NO_OB: [u8; 32] = [
    1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31,
];
const REFERRER: [u8; 32] = [
    133, 15, 45, 110, 2, 164, 122, 248, 36, 208, 154, 182, 157, 196, 45, 112, 203, 40, 203, 250,
    36, 159, 183, 238, 87, 185, 210, 86, 193, 39, 98, 239,
];
const TOKEN_PROGRAM: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const EXPECTED_LEGACY_USDC_LIQUIDITY: [u8; 32] = [
    158, 200, 237, 210, 45, 108, 4, 28, 131, 72, 219, 222, 251, 164, 82, 173, 163, 187, 14, 178,
    165, 129, 210, 221, 78, 164, 139, 200, 82, 47, 174, 121,
];
const EXPECTED_LEGACY_USDC_FEE: [u8; 32] = [
    157, 88, 186, 113, 162, 117, 199, 233, 78, 43, 255, 89, 127, 168, 91, 1, 168, 153, 21, 31, 20,
    48, 234, 175, 23, 41, 24, 23, 62, 237, 92, 190,
];
const EXPECTED_LEGACY_USDC_MINT: [u8; 32] = [
    150, 127, 179, 183, 88, 94, 180, 67, 55, 101, 107, 208, 22, 3, 187, 85, 121, 213, 71, 112, 185,
    212, 11, 30, 174, 76, 12, 195, 168, 12, 109, 220,
];
const EXPECTED_LEGACY_USDC_SUPPLY: [u8; 32] = [
    33, 11, 159, 103, 227, 208, 151, 117, 49, 89, 124, 76, 56, 14, 168, 56, 70, 208, 42, 67, 172,
    23, 50, 219, 73, 146, 145, 38, 194, 156, 48, 239,
];
const EXPECTED_LEGACY_CBBTC_LIQUIDITY: [u8; 32] = [
    157, 166, 0, 110, 16, 78, 97, 222, 6, 216, 39, 187, 149, 138, 92, 159, 167, 254, 91, 16, 248,
    171, 42, 25, 250, 180, 34, 184, 82, 102, 75, 97,
];
const EXPECTED_LEGACY_CBBTC_FEE: [u8; 32] = [
    94, 164, 157, 226, 29, 60, 6, 178, 91, 185, 90, 57, 167, 92, 89, 209, 200, 39, 153, 58, 154,
    176, 247, 89, 36, 222, 27, 3, 25, 190, 92, 103,
];
const EXPECTED_LEGACY_CBBTC_MINT: [u8; 32] = [
    149, 71, 29, 107, 210, 109, 143, 86, 210, 60, 138, 237, 228, 241, 185, 78, 142, 88, 136, 191,
    233, 123, 97, 159, 253, 122, 47, 167, 247, 209, 134, 159,
];
const EXPECTED_LEGACY_CBBTC_SUPPLY: [u8; 32] = [
    10, 98, 102, 149, 21, 9, 163, 57, 38, 149, 201, 18, 76, 121, 112, 230, 22, 40, 173, 59, 252,
    15, 235, 183, 155, 167, 162, 155, 98, 253, 114, 47,
];
const EXPECTED_CURRENT_LIQUIDITY: [u8; 32] = [
    194, 253, 215, 88, 91, 2, 107, 1, 160, 229, 36, 232, 250, 50, 130, 57, 9, 184, 115, 134, 197,
    26, 72, 197, 120, 126, 144, 161, 107, 86, 131, 236,
];
const EXPECTED_CURRENT_FEE: [u8; 32] = [
    248, 254, 52, 156, 55, 79, 73, 156, 153, 48, 154, 26, 41, 216, 167, 205, 93, 160, 219, 123, 24,
    17, 121, 14, 185, 188, 123, 197, 116, 251, 81, 119,
];
const EXPECTED_CURRENT_MINT: [u8; 32] = [
    95, 199, 150, 84, 13, 145, 53, 123, 66, 134, 222, 36, 235, 20, 28, 8, 107, 155, 153, 1, 118,
    184, 96, 225, 134, 95, 3, 196, 210, 166, 104, 140,
];
const EXPECTED_CURRENT_SUPPLY: [u8; 32] = [
    80, 55, 143, 121, 96, 199, 48, 110, 227, 97, 106, 33, 155, 48, 116, 156, 122, 191, 18, 198,
    104, 28, 144, 191, 23, 52, 79, 138, 142, 65, 10, 45,
];
const EXPECTED_LMA_7U3: [u8; 32] = [
    122, 40, 233, 244, 246, 177, 180, 89, 251, 122, 103, 207, 93, 98, 80, 126, 226, 104, 54, 234,
    116, 244, 168, 88, 229, 168, 64, 53, 8, 35, 83, 138,
];
const EXPECTED_LMA_BTU: [u8; 32] = [
    24, 149, 224, 110, 132, 48, 3, 239, 123, 204, 113, 163, 74, 177, 75, 48, 218, 43, 158, 174,
    111, 254, 27, 247, 42, 250, 83, 95, 142, 169, 47, 211,
];
const EXPECTED_OBLIGATION: [u8; 32] = [
    170, 59, 68, 182, 185, 18, 95, 6, 117, 112, 42, 70, 104, 223, 101, 113, 108, 57, 247, 106, 176,
    16, 195, 11, 157, 208, 239, 243, 102, 175, 121, 75,
];
const EXPECTED_USER_METADATA: [u8; 32] = [
    112, 246, 243, 184, 94, 71, 50, 131, 98, 232, 51, 18, 227, 215, 9, 245, 126, 186, 4, 240, 202,
    55, 9, 158, 190, 40, 117, 202, 59, 210, 156, 73,
];
const EXPECTED_REFERRER_TOKEN_STATE: [u8; 32] = [
    175, 130, 24, 66, 170, 138, 69, 111, 13, 81, 84, 149, 158, 142, 238, 56, 149, 199, 207, 156,
    109, 231, 155, 151, 211, 228, 82, 159, 222, 206, 42, 21,
];

fn pk(bytes: [u8; 32]) -> Pubkey {
    Pubkey::new_from_array(bytes)
}

fn write_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn write_i64(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_pk(data: &mut [u8], offset: usize, key: &Pubkey) {
    data[offset..offset + 32].copy_from_slice(key.as_ref());
}

fn next_u64(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}

fn random_pk(state: &mut u64) -> Pubkey {
    let mut bytes = [0u8; 32];
    for chunk in bytes.chunks_mut(8) {
        let value = next_u64(state) | 1;
        chunk.copy_from_slice(&value.to_le_bytes());
    }
    Pubkey::new_from_array(bytes)
}

#[test]
fn fixed_pda_vectors_match_vendor_seed_logic_and_fixture() {
    let program = pk(KLEND_PROGRAM_ID);
    let market_7u3 = pk(MARKET_7U3);
    let market_btu = pk(MARKET_BTU);
    let usdc = pk(USDC_MINT);
    let cbbtc = pk(CBTC_MINT);

    let legacy_usdc = derive_reserve_pdas(
        &program,
        &market_7u3,
        &usdc,
        &pk(RESERVE_D6Q6),
        ReservePdaScheme::Legacy,
    );
    assert_eq!(
        legacy_usdc.liquidity_supply.to_bytes(),
        EXPECTED_LEGACY_USDC_LIQUIDITY
    );
    assert_eq!(
        legacy_usdc.fee_receiver.to_bytes(),
        EXPECTED_LEGACY_USDC_FEE
    );
    assert_eq!(
        legacy_usdc.collateral_mint.to_bytes(),
        EXPECTED_LEGACY_USDC_MINT
    );
    assert_eq!(
        legacy_usdc.collateral_supply.to_bytes(),
        EXPECTED_LEGACY_USDC_SUPPLY
    );

    let legacy_cbbtc = derive_reserve_pdas(
        &program,
        &market_7u3,
        &cbbtc,
        &pk(RESERVE_37JK),
        ReservePdaScheme::Legacy,
    );
    assert_eq!(
        legacy_cbbtc.liquidity_supply.to_bytes(),
        EXPECTED_LEGACY_CBBTC_LIQUIDITY
    );
    assert_eq!(
        legacy_cbbtc.fee_receiver.to_bytes(),
        EXPECTED_LEGACY_CBBTC_FEE
    );
    assert_eq!(
        legacy_cbbtc.collateral_mint.to_bytes(),
        EXPECTED_LEGACY_CBBTC_MINT
    );
    assert_eq!(
        legacy_cbbtc.collateral_supply.to_bytes(),
        EXPECTED_LEGACY_CBBTC_SUPPLY
    );

    let current = derive_reserve_pdas(
        &program,
        &market_btu,
        &usdc,
        &pk(RESERVE_5RVX),
        ReservePdaScheme::Current,
    );
    assert_eq!(
        current.liquidity_supply.to_bytes(),
        EXPECTED_CURRENT_LIQUIDITY
    );
    assert_eq!(current.fee_receiver.to_bytes(), EXPECTED_CURRENT_FEE);
    assert_eq!(current.collateral_mint.to_bytes(), EXPECTED_CURRENT_MINT);
    assert_eq!(
        current.collateral_supply.to_bytes(),
        EXPECTED_CURRENT_SUPPLY
    );
    // Current and legacy schemes are distinct for the same reserve inputs.
    let current_for_d6q6 = derive_reserve_pdas(
        &program,
        &market_7u3,
        &usdc,
        &pk(RESERVE_D6Q6),
        ReservePdaScheme::Current,
    );
    assert_ne!(current_for_d6q6, legacy_usdc);

    assert_eq!(
        derive_lending_market_authority(&program, &market_7u3)
            .unwrap()
            .to_bytes(),
        EXPECTED_LMA_7U3
    );
    assert_eq!(
        derive_lending_market_authority(&program, &market_btu)
            .unwrap()
            .to_bytes(),
        EXPECTED_LMA_BTU
    );
    assert_eq!(
        derive_vanilla_obligation_pda(&program, &pk(WALLET_NO_OB), &market_7u3)
            .unwrap()
            .to_bytes(),
        EXPECTED_OBLIGATION
    );
    assert_eq!(
        derive_user_metadata_pda(&program, &pk(WALLET_NO_OB))
            .unwrap()
            .to_bytes(),
        EXPECTED_USER_METADATA
    );
    assert_eq!(
        derive_referrer_token_state(&program, &pk(REFERRER), &pk(RESERVE_37JK))
            .unwrap()
            .to_bytes(),
        EXPECTED_REFERRER_TOKEN_STATE
    );
}

#[test]
fn pda_derivation_properties_hold_over_deterministic_inputs() {
    let program = pk(KLEND_PROGRAM_ID);
    let mut state = 0x51ed_270b_u64;
    for _ in 0..64 {
        let owner = random_pk(&mut state);
        let market = random_pk(&mut state);
        let mint = random_pk(&mut state);
        let reserve = random_pk(&mut state);
        let referrer = random_pk(&mut state);

        let legacy =
            derive_reserve_pdas(&program, &market, &mint, &reserve, ReservePdaScheme::Legacy);
        let legacy_again =
            derive_reserve_pdas(&program, &market, &mint, &reserve, ReservePdaScheme::Legacy);
        assert_eq!(legacy, legacy_again);
        assert_eq!(
            legacy.liquidity_supply,
            Pubkey::find_program_address(
                &[b"reserve_liq_supply", market.as_ref(), mint.as_ref()],
                &program,
            )
            .0
        );
        assert_eq!(
            legacy.fee_receiver,
            Pubkey::find_program_address(
                &[b"fee_receiver", market.as_ref(), mint.as_ref()],
                &program,
            )
            .0
        );
        assert_eq!(
            legacy.collateral_mint,
            Pubkey::find_program_address(
                &[b"reserve_coll_mint", market.as_ref(), mint.as_ref()],
                &program,
            )
            .0
        );
        assert_eq!(
            legacy.collateral_supply,
            Pubkey::find_program_address(
                &[b"reserve_coll_supply", market.as_ref(), mint.as_ref()],
                &program,
            )
            .0
        );

        let current = derive_reserve_pdas(
            &program,
            &market,
            &mint,
            &reserve,
            ReservePdaScheme::Current,
        );
        assert_eq!(
            current.liquidity_supply,
            Pubkey::find_program_address(&[b"reserve_liq_supply", reserve.as_ref()], &program,).0
        );
        assert_eq!(
            current.fee_receiver,
            Pubkey::find_program_address(&[b"fee_receiver", reserve.as_ref()], &program).0
        );
        assert_eq!(
            current.collateral_mint,
            Pubkey::find_program_address(&[b"reserve_coll_mint", reserve.as_ref()], &program,).0
        );
        assert_eq!(
            current.collateral_supply,
            Pubkey::find_program_address(&[b"reserve_coll_supply", reserve.as_ref()], &program,).0
        );

        let default = Pubkey::default();
        assert_eq!(
            derive_vanilla_obligation_pda(&program, &owner, &market).unwrap(),
            Pubkey::find_program_address(
                &[
                    &[0u8],
                    &[0u8],
                    owner.as_ref(),
                    market.as_ref(),
                    default.as_ref(),
                    default.as_ref(),
                ],
                &program,
            )
            .0
        );
        assert_eq!(
            derive_user_metadata_pda(&program, &owner).unwrap(),
            Pubkey::find_program_address(&[b"user_meta", owner.as_ref()], &program).0
        );
        assert_eq!(
            derive_lending_market_authority(&program, &market).unwrap(),
            Pubkey::find_program_address(&[b"lma", market.as_ref()], &program).0
        );
        assert_eq!(
            derive_referrer_token_state(&program, &referrer, &reserve).unwrap(),
            Pubkey::find_program_address(
                &[b"referrer_acc", referrer.as_ref(), reserve.as_ref()],
                &program,
            )
            .0
        );
    }
}

#[test]
fn account_discriminators_match_vendor_anchor_names() {
    let check = |name: &str, expected: [u8; 8]| {
        let digest = Sha256::digest(format!("account:{name}").as_bytes());
        assert_eq!(&digest[..8], &expected);
    };
    check("Obligation", OBLIGATION_DISCRIMINATOR);
    check("Reserve", RESERVE_DISCRIMINATOR);
    check("UserMetadata", USER_METADATA_DISCRIMINATOR);
}

fn encode_reserve(reserve: &Pubkey, market: &Pubkey, mint: &Pubkey) -> Vec<u8> {
    let mut data = vec![0u8; RESERVE_DATA_LEN];
    data[..8].copy_from_slice(&RESERVE_DISCRIMINATOR);
    write_u64(&mut data, 8, 1);
    write_u64(&mut data, 16, 4_830_584_281);
    data[24] = 0;
    data[25] = 0x3f;
    write_u32(&mut data, 28, 1_700_000_000);
    write_pk(&mut data, 32, market);
    // farm_collateral uses the legacy NULL_PUBKEY sentinel; farm_debt stays default.
    data[64..96].copy_from_slice(&[
        11, 193, 238, 216, 208, 116, 241, 195, 55, 212, 76, 22, 75, 202, 40, 216, 76, 206, 27, 169,
        138, 64, 177, 28, 19, 90, 156, 0, 0, 0, 0, 0,
    ]);
    write_pk(&mut data, 128, mint);
    write_pk(&mut data, 160, reserve);
    write_pk(&mut data, 192, market);
    write_u64(&mut data, 224, 2_000_000_000);
    write_u128(&mut data, 232, 1_152_921_512_677_297_508_247_928_832);
    write_u128(&mut data, 248, 1_152_921_504_606_846_976);
    write_u64(&mut data, 264, 1_700_000_000);
    write_u64(&mut data, 272, 6);
    for (index, limb) in [1_152_921_504_606_846_976u64, 0, 0, 0].iter().enumerate() {
        write_u64(&mut data, 296 + index * 8, *limb);
    }
    write_u128(&mut data, 344, 11);
    write_u128(&mut data, 360, 22);
    write_u128(&mut data, 376, 33);
    write_pk(&mut data, 408, &pk(TOKEN_PROGRAM));
    write_pk(&mut data, 2560, reserve);
    write_u64(&mut data, 2592, 1_000_000_000);
    write_pk(&mut data, 2600, market);
    data[4856] = 0;
    data[4862] = 0;
    data[4864] = 0;
    data[4870] = 10;
    data[4872] = 80;
    data[4873] = 90;
    write_u64(&mut data, 5016, 50_000_000_000);
    write_pk(&mut data, 5112, mint);
    write_pk(&mut data, 5160, reserve);
    write_pk(&mut data, 5192, market);
    write_pk(&mut data, 5224, mint);
    write_i64(&mut data, 5416, 1_000_000);
    write_i64(&mut data, 5424, 250);
    write_u64(&mut data, 5432, 1_690_000_000);
    write_u64(&mut data, 5440, 60);
    for (index, byte) in data[5480..5500].iter_mut().enumerate() {
        *byte = u8::try_from(index).unwrap();
    }
    data[5500] = 1;
    write_u64(&mut data, 6968, 77);
    data
}

fn encode_obligation(
    owner: &Pubkey,
    market: &Pubkey,
    deposits: &[Pubkey],
    borrows: &[Pubkey],
) -> Vec<u8> {
    let mut data = vec![0u8; OBLIGATION_DATA_LEN];
    data[..8].copy_from_slice(&OBLIGATION_DISCRIMINATOR);
    write_u64(&mut data, 8, 0);
    write_u64(&mut data, 16, 4_830_584_281);
    data[24] = 0;
    data[25] = 0x3f;
    write_u32(&mut data, 28, 1_700_000_000);
    write_pk(&mut data, 32, market);
    write_pk(&mut data, 64, owner);
    for (index, reserve) in deposits.iter().take(8).enumerate() {
        let base = 96 + index * 136;
        write_pk(&mut data, base, reserve);
        write_u64(&mut data, base + 32, 100 + index as u64);
        write_u128(&mut data, base + 40, 500 + index as u128);
        write_u64(&mut data, base + 56, 7 + index as u64);
    }
    write_u128(&mut data, 1192, 1_234_567);
    for (index, reserve) in borrows.iter().take(5).enumerate() {
        let base = 1208 + index * 200;
        write_pk(&mut data, base, reserve);
        for (limb_index, limb) in [1_152_921_504_606_846_976u64, 2, 3, 4].iter().enumerate() {
            write_u64(&mut data, base + 32 + limb_index * 8, *limb);
        }
        write_u64(&mut data, base + 80, 1_700_000_001);
        write_u128(&mut data, base + 88, 9_000_000 + index as u128);
    }
    write_u128(&mut data, 2208, 11_000_000);
    write_u128(&mut data, 2224, 22_000_000);
    write_u128(&mut data, 2240, 33_000_000);
    write_u128(&mut data, 2256, 44_000_000);
    data[2285] = 2;
    data[2286] = 1;
    data[2287] = 1;
    write_pk(&mut data, 2288, owner);
    data[2323] = 3;
    write_pk(&mut data, 2760, market);
    data
}

fn encode_user_metadata(owner: &Pubkey, referrer: &Pubkey, lookup_table: &Pubkey) -> Vec<u8> {
    let mut data = vec![0u8; USER_METADATA_DATA_LEN];
    data[..8].copy_from_slice(&USER_METADATA_DISCRIMINATOR);
    write_pk(&mut data, 8, referrer);
    write_u64(&mut data, 40, 254);
    write_pk(&mut data, 48, lookup_table);
    write_pk(&mut data, 80, owner);
    data
}

#[test]
fn layout_decode_roundtrip_and_rejection_properties() {
    let mut state = 0x7a11_0c5e_u64;
    for _ in 0..32 {
        let owner = random_pk(&mut state);
        let market = random_pk(&mut state);
        let mint = random_pk(&mut state);
        let reserve = random_pk(&mut state);
        let reserve_second = random_pk(&mut state);
        let referrer = random_pk(&mut state);
        let lookup = random_pk(&mut state);

        let reserve_data = encode_reserve(&reserve, &market, &mint);
        let decoded_reserve = decode_reserve(&reserve_data).expect("reserve roundtrip");
        assert_eq!(decoded_reserve.version, 1);
        assert_eq!(decoded_reserve.last_update_slot, 4_830_584_281);
        assert!(!decoded_reserve.stale);
        assert_eq!(decoded_reserve.price_status, 0x3f);
        assert_eq!(decoded_reserve.last_update_timestamp, 1_700_000_000);
        assert_eq!(decoded_reserve.lending_market, market.to_string());
        assert!(decoded_reserve.farm_collateral.is_none());
        assert!(decoded_reserve.farm_debt.is_none());
        assert_eq!(decoded_reserve.mint, mint.to_string());
        assert_eq!(decoded_reserve.supply_vault, reserve.to_string());
        assert_eq!(decoded_reserve.fee_vault, market.to_string());
        assert_eq!(decoded_reserve.mint_decimals, 6);
        assert_eq!(decoded_reserve.total_available_amount, 2_000_000_000);
        assert_eq!(
            decoded_reserve.borrowed_amount_sf,
            1_152_921_512_677_297_508_247_928_832
        );
        assert_eq!(decoded_reserve.accumulated_protocol_fees_sf, 11);
        assert_eq!(decoded_reserve.accumulated_referrer_fees_sf, 22);
        assert_eq!(decoded_reserve.pending_referrer_fees_sf, 33);
        let token_program_text = pk(TOKEN_PROGRAM).to_string();
        assert_eq!(
            decoded_reserve.token_program.as_deref(),
            Some(token_program_text.as_str())
        );
        assert_eq!(
            decoded_reserve.collateral_mint.as_deref(),
            Some(reserve.to_string().as_str())
        );
        assert_eq!(decoded_reserve.collateral_mint_total_supply, 1_000_000_000);
        assert_eq!(
            decoded_reserve.collateral_supply_vault.as_deref(),
            Some(market.to_string().as_str())
        );
        assert_eq!(decoded_reserve.deposit_limit, 50_000_000_000);
        assert_eq!(decoded_reserve.loan_to_value_pct, 80);
        assert_eq!(decoded_reserve.liquidation_threshold_pct, 90);
        assert_eq!(
            decoded_reserve.deposit_withdrawal_cap.config_capacity,
            1_000_000
        );
        assert_eq!(decoded_reserve.deposit_withdrawal_cap.current_total, 250);
        assert_eq!(decoded_reserve.queued_collateral_amount, 77);
        assert!(decoded_reserve.disable_usage_as_coll_outside_emode);
        let expected_groups: [u8; 20] = core::array::from_fn(|index| index as u8);
        assert_eq!(decoded_reserve.elevation_groups, expected_groups);

        // Truncation and discriminator/version mutations reject.
        assert!(decode_reserve(&reserve_data[..RESERVE_DATA_LEN - 1]).is_err());
        let mut bad = reserve_data.clone();
        bad[0] ^= 1;
        assert!(decode_reserve(&bad).is_err());
        let mut bad_version = reserve_data;
        write_u64(&mut bad_version, 8, 2);
        assert!(decode_reserve(&bad_version).is_err());

        let obligation_data =
            encode_obligation(&owner, &market, &[reserve, reserve_second], &[mint]);
        let decoded_obligation = decode_obligation(&obligation_data).expect("obligation roundtrip");
        assert_eq!(decoded_obligation.tag, 0);
        assert_eq!(decoded_obligation.lending_market, market.to_string());
        assert_eq!(decoded_obligation.owner, owner.to_string());
        assert_eq!(decoded_obligation.deposits.len(), 2);
        assert_eq!(decoded_obligation.deposits[0].reserve, reserve.to_string());
        assert_eq!(
            decoded_obligation.deposits[0].deposited_certificate_atoms,
            100
        );
        assert_eq!(
            decoded_obligation.deposits[1].deposited_certificate_atoms,
            101
        );
        assert_eq!(decoded_obligation.deposited_value_sf, 1_234_567);
        assert_eq!(decoded_obligation.borrows.len(), 1);
        assert_eq!(decoded_obligation.borrows[0].reserve, mint.to_string());
        assert_eq!(decoded_obligation.borrows[0].borrowed_amount_sf, 9_000_000);
        assert_eq!(
            decoded_obligation.borrows[0]
                .cumulative_borrow_rate_sf
                .value(),
            WideUint::from_limbs_256([1_152_921_504_606_846_976, 2, 3, 4])
        );
        assert_eq!(
            decoded_obligation.borrow_factor_adjusted_debt_value_sf,
            11_000_000
        );
        assert_eq!(
            decoded_obligation.borrowed_assets_market_value_sf,
            22_000_000
        );
        assert_eq!(decoded_obligation.allowed_borrow_value_sf, 33_000_000);
        assert_eq!(decoded_obligation.unhealthy_borrow_value_sf, 44_000_000);
        assert_eq!(decoded_obligation.elevation_group, 2);
        assert_eq!(decoded_obligation.num_obsolete_deposit_reserves, 1);
        assert_eq!(decoded_obligation.has_debt, 1);
        assert_eq!(decoded_obligation.referrer, owner.to_string());
        assert_eq!(decoded_obligation.num_obsolete_borrow_reserves, 3);
        assert_eq!(decoded_obligation.pending_owner, market.to_string());
        assert!(decode_obligation(&obligation_data[..OBLIGATION_DATA_LEN - 1]).is_err());
        let mut bad_ob = obligation_data.clone();
        bad_ob[0] ^= 1;
        assert!(decode_obligation(&bad_ob).is_err());
        let mut bad_tag = obligation_data;
        write_u64(&mut bad_tag, 8, 256);
        assert!(decode_obligation(&bad_tag).is_err());

        let metadata_data = encode_user_metadata(&owner, &referrer, &lookup);
        let decoded_metadata =
            decode_user_metadata(&metadata_data).expect("user metadata roundtrip");
        assert_eq!(decoded_metadata.referrer, referrer.to_string());
        assert_eq!(decoded_metadata.bump, 254);
        assert_eq!(decoded_metadata.user_lookup_table, lookup.to_string());
        assert_eq!(decoded_metadata.owner, owner.to_string());
        assert!(decode_user_metadata(&metadata_data[..USER_METADATA_DATA_LEN - 1]).is_err());
        let mut bad_meta = metadata_data;
        bad_meta[0] ^= 1;
        assert!(decode_user_metadata(&bad_meta).is_err());
        // Owner field zero is rejected.
        let mut zero_owner = encode_user_metadata(&owner, &referrer, &lookup);
        zero_owner[80..112].fill(0);
        assert!(decode_user_metadata(&zero_owner).is_err());
    }
    // WalletAddress byte conversion roundtrips without storing a base58 literal.
    let owner = pk(WALLET_NO_OB);
    assert_eq!(
        WalletAddress::from_bytes(owner.to_bytes()).bytes(),
        WALLET_NO_OB
    );
}

// ---------------------------------------------------------------------------
// T11a: fixtures/klend/position/layout.json independent layout/fixed vectors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(map) => map
                .get(key)
                .unwrap_or_else(|| panic!("missing JSON key {key}")),
            _ => panic!("JSON value is not an object when reading {key}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) | Json::Number(text) => text,
            _ => panic!("JSON value is not a string: {self:?}"),
        }
    }

    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("JSON value is not an array: {self:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        self.as_str().parse().unwrap()
    }

    fn as_u128(&self) -> u128 {
        self.as_str().parse().unwrap()
    }

    fn as_usize(&self) -> usize {
        usize::try_from(self.as_u64()).unwrap()
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn parse(mut self) -> Json {
        let value = self.value();
        self.skip_ws();
        assert!(self.pos == self.bytes.len(), "trailing JSON data");
        value
    }

    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Json::Str(self.string()),
            Some(b't') => {
                self.literal("true");
                Json::Bool(true)
            }
            Some(b'f') => {
                self.literal("false");
                Json::Bool(false)
            }
            Some(b'n') => {
                self.literal("null");
                Json::Null
            }
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.number(),
            other => panic!("unexpected JSON byte {other:?} at {}", self.pos),
        }
    }

    fn object(&mut self) -> Json {
        self.expect(b'{');
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Json::Obj(map);
        }
        loop {
            self.skip_ws();
            let key = self.string();
            self.skip_ws();
            self.expect(b':');
            let value = self.value();
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Json::Obj(map);
                }
                other => panic!("unexpected JSON object separator {other:?}"),
            }
        }
    }

    fn array(&mut self) -> Json {
        self.expect(b'[');
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Json::Arr(items);
        }
        loop {
            items.push(self.value());
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Json::Arr(items);
                }
                other => panic!("unexpected JSON array separator {other:?}"),
            }
        }
    }

    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut text = String::new();
        loop {
            let byte = self.peek().expect("unterminated JSON string");
            self.pos += 1;
            match byte {
                b'"' => return text,
                b'\\' => {
                    let escape = self.peek().expect("unterminated JSON escape");
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{0008}'),
                        b'f' => text.push('\u{000c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let hex =
                                std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).unwrap();
                            self.pos += 4;
                            let code = u32::from_str_radix(hex, 16).unwrap();
                            text.push(char::from_u32(code).unwrap());
                        }
                        other => panic!("unsupported JSON escape {other}"),
                    }
                }
                other => text.push(char::from(other)),
            }
        }
    }

    fn number(&mut self) -> Json {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte == b'-'
                || byte == b'+'
                || byte == b'.'
                || byte == b'e'
                || byte == b'E'
                || byte.is_ascii_digit()
            {
                self.pos += 1;
            } else {
                break;
            }
        }
        Json::Number(
            std::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap()
                .to_string(),
        )
    }

    fn literal(&mut self, expected: &str) {
        let slice = &self.bytes[self.pos..self.pos + expected.len()];
        assert_eq!(slice, expected.as_bytes());
        self.pos += expected.len();
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) {
        assert_eq!(
            self.peek(),
            Some(expected),
            "unexpected JSON byte at {}",
            self.pos
        );
        self.pos += 1;
    }
}

fn layout_fixture() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/klend/position/layout.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    JsonParser::new(&text).parse()
}

fn fixture_account<'a>(fixture: &'a Json, account: &str) -> &'a Json {
    fixture.get("accounts").get(account)
}

fn fixture_field<'a>(fixture: &'a Json, account: &str, name: &str) -> &'a Json {
    fixture_account(fixture, account)
        .get("fields")
        .as_arr()
        .iter()
        .find(|field| field.get("name").as_str() == name)
        .unwrap_or_else(|| panic!("missing layout field {account}.{name}"))
}

fn fixture_offset(fixture: &Json, account: &str, name: &str) -> usize {
    fixture_field(fixture, account, name)
        .get("offset")
        .as_usize()
}

fn fixture_width(fixture: &Json, account: &str, name: &str) -> usize {
    fixture_field(fixture, account, name)
        .get("width")
        .as_usize()
}

fn write_field_bytes(data: &mut [u8], fixture: &Json, account: &str, name: &str, bytes: &[u8]) {
    let offset = fixture_offset(fixture, account, name);
    let width = fixture_width(fixture, account, name);
    assert_eq!(
        bytes.len(),
        width,
        "field width mismatch for {account}.{name}"
    );
    data[offset..offset + width].copy_from_slice(bytes);
}

fn write_field_u64(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: u64) {
    write_field_bytes(data, fixture, account, name, &value.to_le_bytes());
}

fn write_field_u128(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: u128) {
    write_field_bytes(data, fixture, account, name, &value.to_le_bytes());
}

fn write_field_u32(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: u32) {
    write_field_bytes(data, fixture, account, name, &value.to_le_bytes());
}

fn write_field_u16(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: u16) {
    write_field_bytes(data, fixture, account, name, &value.to_le_bytes());
}

fn write_field_u8(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: u8) {
    write_field_bytes(data, fixture, account, name, &[value]);
}

fn write_field_i64(data: &mut [u8], fixture: &Json, account: &str, name: &str, value: i64) {
    write_field_bytes(data, fixture, account, name, &value.to_le_bytes());
}

fn write_field_text(data: &mut [u8], fixture: &Json, account: &str, name: &str, text: &str) {
    let width = fixture_width(fixture, account, name);
    let mut bytes = vec![0u8; width];
    bytes[..text.len()].copy_from_slice(text.as_bytes());
    write_field_bytes(data, fixture, account, name, &bytes);
}

fn write_field_pk(data: &mut [u8], fixture: &Json, account: &str, name: &str, key: &Pubkey) {
    write_field_bytes(data, fixture, account, name, key.as_ref());
}

fn encode_market_from_fixture(fixture: &Json, owner: &Pubkey) -> Vec<u8> {
    let mut data = vec![0u8; MARKET_DATA_LEN];
    let discriminator: Vec<u8> = fixture_account(fixture, "market")
        .get("discriminator")
        .as_arr()
        .iter()
        .map(|byte| u8::try_from(byte.as_u64()).unwrap())
        .collect();
    data[..8].copy_from_slice(&discriminator);
    write_field_u64(&mut data, fixture, "market", "version", 1);
    write_field_pk(&mut data, fixture, "market", "lending_market_owner", owner);
    data
}

#[test]
fn t11a_layout_fixture_table_is_complete_and_bounds_checked() {
    let fixture = layout_fixture();
    let expected: [(&str, usize, [u8; 8]); 3] = [
        ("market", MARKET_DATA_LEN, MARKET_DISCRIMINATOR),
        ("reserve", RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR),
        ("obligation", OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR),
    ];
    let mut categories = BTreeSet::new();
    for (account, data_len, discriminator) in expected {
        let entry = fixture_account(&fixture, account);
        assert_eq!(entry.get("data_len").as_usize(), data_len);
        assert_eq!(entry.get("version_offset").as_usize(), 8);
        assert_eq!(entry.get("version_width").as_usize(), 8);
        let fixture_discriminator: Vec<u8> = entry
            .get("discriminator")
            .as_arr()
            .iter()
            .map(|byte| u8::try_from(byte.as_u64()).unwrap())
            .collect();
        assert_eq!(fixture_discriminator, discriminator);
        let fields = entry.get("fields").as_arr();
        assert!(!fields.is_empty());
        let mut names = BTreeSet::new();
        for field in fields {
            let name = field.get("name").as_str();
            assert!(
                names.insert(name.to_string()),
                "duplicate field {account}.{name}"
            );
            let offset = field.get("offset").as_usize();
            let width = field.get("width").as_usize();
            assert!(offset >= 8, "{account}.{name} overlaps discriminator");
            assert!(width > 0, "{account}.{name} has zero width");
            assert!(
                offset + width <= data_len,
                "{account}.{name} exceeds account data length"
            );
            assert!(!field.get("unit").as_str().is_empty());
            assert!(!field.get("vendor").as_str().is_empty());
            categories.insert(field.get("category").as_str().to_string());
        }
    }
    for required in ["rate", "term", "group", "cap", "oracle", "cumulative"] {
        assert!(
            categories.contains(required),
            "fixture table must cover category {required}"
        );
    }
}

#[test]
fn t11a_layout_offsets_widths_and_units_match_decode() {
    let fixture = layout_fixture();
    let owner = pk(MARKET_7U3);
    let owner_cached = pk(MARKET_BTU);
    let council = pk(USDC_MINT);
    let reserve_key = pk(RESERVE_D6Q6);
    let mint_key = pk(CBTC_MINT);
    let proposer = pk(WALLET_NO_OB);
    let permission = pk(REFERRER);

    // Market: rate, term, group, cap and oracle-adjacent fields at fixture offsets.
    let mut market_data = encode_market_from_fixture(&fixture, &owner);
    write_field_pk(
        &mut market_data,
        &fixture,
        "market",
        "lending_market_owner_cached",
        &owner_cached,
    );
    write_field_text(
        &mut market_data,
        &fixture,
        "market",
        "quote_currency",
        "USD",
    );
    write_field_text(&mut market_data, &fixture, "market", "name", "MainMarket");
    write_field_u16(
        &mut market_data,
        &fixture,
        "market",
        "referral_fee_bps",
        250,
    );
    write_field_u8(&mut market_data, &fixture, "market", "emergency_mode", 1);
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "autodeleverage_enabled",
        1,
    );
    write_field_u8(&mut market_data, &fixture, "market", "borrow_disabled", 1);
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "liquidation_max_debt_close_factor_pct",
        25,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "insolvency_risk_unhealthy_ltv_pct",
        95,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_full_liquidation_value_threshold",
        2_000_000,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "max_liquidatable_debt_market_value_at_once",
        500_000,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "global_allowed_borrow_value",
        45_000_000,
    );
    write_field_pk(
        &mut market_data,
        &fixture,
        "market",
        "emergency_council",
        &council,
    );
    write_field_u16(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].max_liquidation_bonus_bps",
        125,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].id",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].ltv_pct",
        85,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].liquidation_threshold_pct",
        90,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].allow_new_loans",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].max_reserves_as_collateral",
        4,
    );
    write_field_pk(
        &mut market_data,
        &fixture,
        "market",
        "elevation_groups[0].debt_reserve",
        &mint_key,
    );
    write_field_u128(
        &mut market_data,
        &fixture,
        "market",
        "min_net_value_in_obligation_sf",
        1_152_921_504,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_value_skip_liquidation_ltv_checks",
        10,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_value_skip_liquidation_bf_checks",
        20,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "individual_autodeleverage_margin_call_period_secs",
        3_600,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_initial_deposit_amount",
        100_000,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "obligation_order_execution_enabled",
        1,
    );
    write_field_u8(&mut market_data, &fixture, "market", "immutable", 1);
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "obligation_order_creation_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "price_triggered_liquidation_disabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "mature_reserve_debt_liquidation_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "obligation_borrow_debt_term_liquidation_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "borrow_order_creation_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "borrow_order_execution_enabled",
        1,
    );
    write_field_pk(
        &mut market_data,
        &fixture,
        "market",
        "proposer_authority",
        &proposer,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_borrow_order_fill_value",
        2,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "withdraw_ticket_issuance_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "withdraw_ticket_redemption_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "obligation_borrow_rollover_configuration_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "obligation_borrow_migration_to_fixed_execution_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "withdraw_ticket_cancellation_enabled",
        1,
    );
    write_field_u8(
        &mut market_data,
        &fixture,
        "market",
        "disable_nonce_block",
        1,
    );
    write_field_u16(
        &mut market_data,
        &fixture,
        "market",
        "reserve_rewards_max_apr_bps",
        500,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_withdraw_queued_liquidity_value",
        3,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "fixed_term_rollover_window_duration_seconds",
        7_200,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "open_term_rollover_window_duration_seconds",
        3_600,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_partial_rollover_value",
        100,
    );
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "term_based_full_liquidation_duration_secs",
        86_400,
    );
    write_field_pk(
        &mut market_data,
        &fixture,
        "market",
        "permissioning_authority",
        &permission,
    );
    write_field_u64(&mut market_data, &fixture, "market", "permissioned_ops", 7);
    write_field_u64(
        &mut market_data,
        &fixture,
        "market",
        "min_obligation_order_execution_value",
        4,
    );

    let market = decode_market(&market_data).expect("market decode");
    assert_eq!(market.version, 1);
    assert_eq!(market.bump_seed, 0);
    assert_eq!(market.lending_market_owner, owner.to_string());
    assert_eq!(market.lending_market_owner_cached, owner_cached.to_string());
    assert_eq!(market.quote_currency, "USD");
    assert_eq!(market.name, "MainMarket");
    assert_eq!(market.referral_fee_bps, 250);
    assert!(market.emergency_mode);
    assert!(market.autodeleverage_enabled);
    assert!(market.borrow_disabled);
    assert_eq!(market.liquidation_max_debt_close_factor_pct, 25);
    assert_eq!(market.insolvency_risk_unhealthy_ltv_pct, 95);
    assert_eq!(market.min_full_liquidation_value_threshold, 2_000_000);
    assert_eq!(market.max_liquidatable_debt_market_value_at_once, 500_000);
    assert_eq!(market.global_allowed_borrow_value, 45_000_000);
    assert_eq!(
        market.emergency_council.as_deref(),
        Some(council.to_string().as_str())
    );
    let group = &market.elevation_groups[0];
    assert_eq!(group.max_liquidation_bonus_bps, 125);
    assert_eq!(group.id, 1);
    assert_eq!(group.ltv_pct, 85);
    assert_eq!(group.liquidation_threshold_pct, 90);
    assert!(group.allow_new_loans);
    assert_eq!(group.max_reserves_as_collateral, 4);
    assert_eq!(
        group.debt_reserve.as_deref(),
        Some(mint_key.to_string().as_str())
    );
    assert_eq!(market.elevation_groups[1].id, 0);
    assert_eq!(market.min_net_value_in_obligation_sf, 1_152_921_504);
    assert_eq!(market.min_value_skip_liquidation_ltv_checks, 10);
    assert_eq!(market.min_value_skip_liquidation_bf_checks, 20);
    assert_eq!(
        market.individual_autodeleverage_margin_call_period_secs,
        3_600
    );
    assert_eq!(market.min_initial_deposit_amount, 100_000);
    assert!(market.obligation_order_execution_enabled);
    assert!(market.immutable);
    assert!(market.obligation_order_creation_enabled);
    assert!(market.price_triggered_liquidation_disabled);
    assert!(market.mature_reserve_debt_liquidation_enabled);
    assert!(market.obligation_borrow_debt_term_liquidation_enabled);
    assert!(market.borrow_order_creation_enabled);
    assert!(market.borrow_order_execution_enabled);
    assert_eq!(
        market.proposer_authority.as_deref(),
        Some(proposer.to_string().as_str())
    );
    assert_eq!(market.min_borrow_order_fill_value, 2);
    assert!(market.withdraw_ticket_issuance_enabled);
    assert!(market.withdraw_ticket_redemption_enabled);
    assert!(market.obligation_borrow_rollover_configuration_enabled);
    assert!(market.obligation_borrow_migration_to_fixed_execution_enabled);
    assert!(market.withdraw_ticket_cancellation_enabled);
    assert!(market.disable_nonce_block);
    assert_eq!(market.reserve_rewards_max_apr_bps, 500);
    assert_eq!(market.min_withdraw_queued_liquidity_value, 3);
    assert_eq!(market.fixed_term_rollover_window_duration_seconds, 7_200);
    assert_eq!(market.open_term_rollover_window_duration_seconds, 3_600);
    assert_eq!(market.min_partial_rollover_value, 100);
    assert_eq!(market.term_based_full_liquidation_duration_secs, 86_400);
    assert_eq!(
        market.permissioning_authority.as_deref(),
        Some(permission.to_string().as_str())
    );
    assert_eq!(market.permissioned_ops, 7);
    assert_eq!(market.min_obligation_order_execution_value, 4);

    // Reserve: rates, terms, groups, caps, oracles and cumulative factors.
    let mut reserve_data = vec![0u8; RESERVE_DATA_LEN];
    reserve_data[..8].copy_from_slice(&RESERVE_DISCRIMINATOR);
    write_field_u64(&mut reserve_data, &fixture, "reserve", "version", 1);
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "lending_market",
        &owner,
    );
    write_field_pk(&mut reserve_data, &fixture, "reserve", "mint", &mint_key);
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "token_program",
        &pk(TOKEN_PROGRAM),
    );
    write_field_text(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.name",
        "USDC",
    );
    write_field_u64(&mut reserve_data, &fixture, "reserve", "mint_decimals", 6);
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "deposit_limit_crossed_timestamp",
        111,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "borrow_limit_crossed_timestamp",
        222,
    );
    write_field_bytes(
        &mut reserve_data,
        &fixture,
        "reserve",
        "cumulative_borrow_rate_bsf.value",
        &[0u8; 32],
    );
    let cumulative_offset = fixture_offset(&fixture, "reserve", "cumulative_borrow_rate_bsf.value");
    for (index, limb) in [1_152_921_504_606_846_976u64, 2, 3, 4].iter().enumerate() {
        reserve_data[cumulative_offset + index * 8..cumulative_offset + index * 8 + 8]
            .copy_from_slice(&limb.to_le_bytes());
    }
    write_field_u128(
        &mut reserve_data,
        &fixture,
        "reserve",
        "absolute_referral_rate_sf",
        333,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "rewards_amount_available",
        444,
    );
    write_field_u8(&mut reserve_data, &fixture, "reserve", "config.status", 0);
    write_field_u16(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.host_fixed_interest_rate_bps",
        1_234,
    );
    write_field_u16(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.min_deleveraging_bonus_bps",
        55,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.block_ctoken_usage",
        1,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.early_repay_remaining_interest_pct",
        40,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.interest_rate_basis",
        1,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.protocol_order_execution_fee_pct",
        5,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.protocol_take_rate_pct",
        10,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.protocol_liquidation_fee_pct",
        15,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.loan_to_value_pct",
        80,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.liquidation_threshold_pct",
        90,
    );
    write_field_u16(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.min_liquidation_bonus_bps",
        100,
    );
    write_field_u16(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.max_liquidation_bonus_bps",
        200,
    );
    write_field_u16(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.bad_debt_liquidation_bonus_bps",
        50,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deleveraging_margin_call_period_secs",
        600,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deleveraging_threshold_decrease_bps_per_day",
        25,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.fees.origination_fee_sf",
        123,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.fees.flash_loan_fee_sf",
        456,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[0].utilization_rate_bps",
        0,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[0].borrow_rate_bps",
        100,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[1].utilization_rate_bps",
        5_000,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[1].borrow_rate_bps",
        200,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[10].utilization_rate_bps",
        10_000,
    );
    write_field_u32(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_rate_curve.points[10].borrow_rate_bps",
        1_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_factor_pct",
        125,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deposit_limit",
        1_000_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_limit",
        900_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.heuristic.lower",
        1,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.heuristic.upper",
        2,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.heuristic.exp",
        3,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.max_twap_divergence_bps",
        300,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.max_age_price_seconds",
        60,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.max_age_twap_seconds",
        120,
    );
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.scope_configuration.price_feed",
        &owner_cached,
    );
    write_field_bytes(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.scope_configuration.price_chain",
        &[1u8, 0, 2, 0, 3, 0, 4, 0],
    );
    write_field_bytes(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.scope_configuration.twap_chain",
        &[5u8, 0, 6, 0, 7, 0, 8, 0],
    );
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.switchboard_configuration.price_aggregator",
        &reserve_key,
    );
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.switchboard_configuration.twap_aggregator",
        &mint_key,
    );
    write_field_pk(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.pyth_configuration.price",
        &owner,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.token_info.block_price_usage",
        1,
    );
    write_field_i64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deposit_withdrawal_cap.config_capacity",
        1_000,
    );
    write_field_i64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deposit_withdrawal_cap.current_total",
        250,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deposit_withdrawal_cap.last_interval_start_timestamp",
        1_690_000_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deposit_withdrawal_cap.config_interval_length_seconds",
        60,
    );
    write_field_i64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_withdrawal_cap.config_capacity",
        2_000,
    );
    write_field_i64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_withdrawal_cap.current_total",
        300,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_withdrawal_cap.last_interval_start_timestamp",
        1_690_000_100,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_withdrawal_cap.config_interval_length_seconds",
        120,
    );
    write_field_bytes(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.elevation_groups",
        &core::array::from_fn::<u8, 20, _>(|index| index as u8),
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.disable_usage_as_coll_outside_emode",
        1,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.utilization_limit_block_borrowing_above_pct",
        75,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.autodeleverage_enabled",
        1,
    );
    write_field_u8(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.proposer_authority_locked",
        1,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_limit_outside_elevation_group",
        500_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.borrow_limit_against_this_collateral_in_elevation_group[0]",
        3_333,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.deleveraging_bonus_increase_bps_per_day",
        7,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_maturity_timestamp",
        1_700_000_000,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.debt_term_seconds",
        86_400,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.rewards_amount_per_accrual_unit",
        99,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "config.permissioned_ops",
        15,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "borrowed_amount_outside_elevation_group",
        1_234,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "borrowed_amounts_against_this_reserve_in_elevation_groups[0]",
        5_678,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "withdraw_queue.queued_collateral_amount",
        77,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "withdraw_queue.next_issued_ticket_sequence_number",
        8,
    );
    write_field_u64(
        &mut reserve_data,
        &fixture,
        "reserve",
        "withdraw_queue.next_withdrawable_ticket_sequence_number",
        7,
    );

    let reserve = decode_reserve(&reserve_data).expect("reserve decode");
    assert_eq!(reserve.version, 1);
    assert_eq!(reserve.mint, mint_key.to_string());
    assert_eq!(reserve.mint_decimals, 6);
    assert_eq!(reserve.deposit_limit_crossed_timestamp, 111);
    assert_eq!(reserve.borrow_limit_crossed_timestamp, 222);
    assert_eq!(
        reserve.cumulative_borrow_rate_sf.value(),
        WideUint::from_limbs_256([1_152_921_504_606_846_976, 2, 3, 4])
    );
    assert_eq!(reserve.absolute_referral_rate_sf, 333);
    assert_eq!(reserve.rewards_amount_available, 444);
    assert_eq!(reserve.host_fixed_interest_rate_bps, 1_234);
    assert_eq!(reserve.min_deleveraging_bonus_bps, 55);
    assert!(reserve.block_ctoken_usage);
    assert_eq!(reserve.early_repay_remaining_interest_pct, 40);
    assert_eq!(reserve.interest_rate_basis, 1);
    assert_eq!(reserve.protocol_order_execution_fee_pct, 5);
    assert_eq!(reserve.protocol_take_rate_pct, 10);
    assert_eq!(reserve.protocol_liquidation_fee_pct, 15);
    assert_eq!(reserve.loan_to_value_pct, 80);
    assert_eq!(reserve.liquidation_threshold_pct, 90);
    assert_eq!(reserve.min_liquidation_bonus_bps, 100);
    assert_eq!(reserve.max_liquidation_bonus_bps, 200);
    assert_eq!(reserve.bad_debt_liquidation_bonus_bps, 50);
    assert_eq!(reserve.deleveraging_margin_call_period_secs, 600);
    assert_eq!(reserve.deleveraging_threshold_decrease_bps_per_day, 25);
    assert_eq!(reserve.origination_fee_sf, 123);
    assert_eq!(reserve.flash_loan_fee_sf, 456);
    assert_eq!(reserve.borrow_rate_curve[0].utilization_rate_bps, 0);
    assert_eq!(reserve.borrow_rate_curve[0].borrow_rate_bps, 100);
    assert_eq!(reserve.borrow_rate_curve[1].utilization_rate_bps, 5_000);
    assert_eq!(reserve.borrow_rate_curve[1].borrow_rate_bps, 200);
    assert_eq!(reserve.borrow_rate_curve[10].utilization_rate_bps, 10_000);
    assert_eq!(reserve.borrow_rate_curve[10].borrow_rate_bps, 1_000);
    assert_eq!(reserve.borrow_factor_pct, 125);
    assert_eq!(reserve.deposit_limit, 1_000_000);
    assert_eq!(reserve.borrow_limit, 900_000);
    assert_eq!(reserve.token_name, "USDC");
    assert_eq!(reserve.price_heuristic_lower, 1);
    assert_eq!(reserve.price_heuristic_upper, 2);
    assert_eq!(reserve.price_heuristic_exp, 3);
    assert_eq!(reserve.max_twap_divergence_bps, 300);
    assert_eq!(reserve.max_age_price_seconds, 60);
    assert_eq!(reserve.max_age_twap_seconds, 120);
    assert_eq!(
        reserve.scope_prices.as_deref(),
        Some(owner_cached.to_string().as_str())
    );
    assert_eq!(reserve.scope_price_chain, [1, 2, 3, 4]);
    assert_eq!(reserve.scope_twap_chain, [5, 6, 7, 8]);
    assert_eq!(
        reserve.switchboard_price_oracle.as_deref(),
        Some(reserve_key.to_string().as_str())
    );
    assert_eq!(
        reserve.switchboard_twap_oracle.as_deref(),
        Some(mint_key.to_string().as_str())
    );
    assert_eq!(
        reserve.pyth_oracle.as_deref(),
        Some(owner.to_string().as_str())
    );
    assert!(reserve.block_price_usage);
    assert_eq!(reserve.deposit_withdrawal_cap.config_capacity, 1_000);
    assert_eq!(reserve.deposit_withdrawal_cap.current_total, 250);
    assert_eq!(
        reserve.deposit_withdrawal_cap.last_interval_start_timestamp,
        1_690_000_000
    );
    assert_eq!(
        reserve
            .deposit_withdrawal_cap
            .config_interval_length_seconds,
        60
    );
    assert_eq!(reserve.debt_withdrawal_cap.config_capacity, 2_000);
    assert_eq!(reserve.debt_withdrawal_cap.current_total, 300);
    assert_eq!(
        reserve.debt_withdrawal_cap.last_interval_start_timestamp,
        1_690_000_100
    );
    assert_eq!(
        reserve.debt_withdrawal_cap.config_interval_length_seconds,
        120
    );
    assert_eq!(
        reserve.elevation_groups,
        core::array::from_fn::<u8, 20, _>(|index| index as u8)
    );
    assert!(reserve.disable_usage_as_coll_outside_emode);
    assert_eq!(reserve.utilization_limit_block_borrowing_above_pct, 75);
    assert!(reserve.autodeleverage_enabled);
    assert!(reserve.proposer_authority_locked);
    assert_eq!(reserve.borrow_limit_outside_elevation_group, 500_000);
    assert_eq!(
        reserve.borrow_limit_against_this_collateral_in_elevation_group[0],
        3_333
    );
    assert_eq!(reserve.deleveraging_bonus_increase_bps_per_day, 7);
    assert_eq!(reserve.debt_maturity_timestamp, 1_700_000_000);
    assert_eq!(reserve.debt_term_seconds, 86_400);
    assert_eq!(reserve.rewards_amount_per_accrual_unit, 99);
    assert_eq!(reserve.permissioned_ops, 15);
    assert_eq!(reserve.borrowed_amount_outside_elevation_group, 1_234);
    assert_eq!(
        reserve.borrowed_amounts_against_this_reserve_in_elevation_groups[0],
        5_678
    );
    assert_eq!(reserve.queued_collateral_amount, 77);
    assert_eq!(reserve.next_issued_ticket_sequence_number, 8);
    assert_eq!(reserve.next_withdrawable_ticket_sequence_number, 7);

    // Obligation: borrow factor, terms, group trackers and order terms.
    let mut obligation_data = vec![0u8; OBLIGATION_DATA_LEN];
    obligation_data[..8].copy_from_slice(&OBLIGATION_DISCRIMINATOR);
    write_field_u64(&mut obligation_data, &fixture, "obligation", "tag", 1);
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "lending_market",
        &owner,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "owner",
        &proposer,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "pending_owner",
        &permission,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "deposits[0].deposit_reserve",
        &reserve_key,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "deposits[0].deposited_amount",
        100,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "deposits[0].market_value_sf",
        500,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "deposits[0].borrowed_amount_against_this_collateral_in_elevation_group",
        12,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "lowest_reserve_deposit_liquidation_ltv",
        77,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "deposited_value_sf",
        999,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].borrow_reserve",
        &mint_key,
    );
    write_field_bytes(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].cumulative_borrow_rate_bsf.value",
        &[0u8; 32],
    );
    let factor_offset = fixture_offset(
        &fixture,
        "obligation",
        "borrows[0].cumulative_borrow_rate_bsf.value",
    );
    for (index, limb) in [11u64, 22, 33, 44].iter().enumerate() {
        obligation_data[factor_offset + index * 8..factor_offset + index * 8 + 8]
            .copy_from_slice(&limb.to_le_bytes());
    }
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].last_borrowed_at_timestamp",
        1_700_000_100,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].borrowed_amount_sf",
        9_000,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].market_value_sf",
        8_800,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].borrow_factor_adjusted_market_value_sf",
        7_700,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].borrowed_amount_outside_elevation_groups",
        6_600,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.auto_rollover_enabled",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.open_term_allowed",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.migration_to_fixed_enabled",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.fixed_term_rollover_window_duration_days",
        7,
    );
    write_field_u32(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.max_borrow_rate_bps",
        1_500,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].fixed_term_borrow_rollover_config.min_debt_term_seconds",
        3_600,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrows[0].borrowed_amount_at_expiration",
        5_500,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrow_factor_adjusted_debt_value_sf",
        1_100,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrowed_assets_market_value_sf",
        2_200,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "allowed_borrow_value_sf",
        3_300,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "unhealthy_borrow_value_sf",
        4_400,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "elevation_group",
        2,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "borrowing_disabled",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "autodeleverage_target_ltv_pct",
        85,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "lowest_reserve_deposit_max_ltv_pct",
        80,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "ownership_transfer_state",
        1,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "highest_borrow_factor_pct",
        125,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "autodeleverage_margin_call_started_timestamp",
        1_700_000_200,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].condition_threshold_sf",
        111,
    );
    write_field_u128(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].opportunity_parameter_sf",
        222,
    );
    write_field_u16(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].min_execution_bonus_bps",
        10,
    );
    write_field_u16(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].max_execution_bonus_bps",
        20,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].condition_type",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].opportunity_type",
        2,
    );
    write_field_u32(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].max_borrow_rate_bps",
        1_300,
    );
    write_field_u32(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].min_debt_term_seconds",
        7_200,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].debt_mint_address",
        &mint_key,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "obligation_orders[0].collateral_mint_address",
        &reserve_key,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.debt_liquidity_mint",
        &mint_key,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.remaining_debt_amount",
        333,
    );
    write_field_pk(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.filled_debt_destination",
        &proposer,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.min_debt_term_seconds",
        1_800,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.fillable_until_timestamp",
        1_700_000_300,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.placed_at_timestamp",
        1_700_000_000,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.last_updated_at_timestamp",
        1_700_000_010,
    );
    write_field_u64(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.requested_debt_amount",
        444,
    );
    write_field_u32(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.max_borrow_rate_bps",
        1_200,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.active",
        1,
    );
    write_field_u8(
        &mut obligation_data,
        &fixture,
        "obligation",
        "head_borrow_order.enable_auto_rollover_on_filled_borrows",
        1,
    );

    let obligation = decode_obligation(&obligation_data).expect("obligation decode");
    assert_eq!(obligation.tag, 1);
    assert_eq!(obligation.deposits.len(), 1);
    assert_eq!(obligation.deposits[0].reserve, reserve_key.to_string());
    assert_eq!(obligation.deposits[0].deposited_certificate_atoms, 100);
    assert_eq!(obligation.deposits[0].market_value_sf, 500);
    assert_eq!(
        obligation.deposits[0].borrowed_amount_against_this_collateral_in_elevation_group,
        12
    );
    assert_eq!(obligation.lowest_reserve_deposit_liquidation_ltv, 77);
    assert_eq!(obligation.deposited_value_sf, 999);
    assert_eq!(obligation.borrows.len(), 1);
    let borrow = &obligation.borrows[0];
    assert_eq!(borrow.reserve, mint_key.to_string());
    assert_eq!(
        borrow.cumulative_borrow_rate_sf.value(),
        WideUint::from_limbs_256([11, 22, 33, 44])
    );
    assert_eq!(borrow.last_borrowed_at_timestamp, 1_700_000_100);
    assert_eq!(borrow.borrowed_amount_sf, 9_000);
    assert_eq!(borrow.market_value_sf, 8_800);
    assert_eq!(borrow.borrow_factor_adjusted_market_value_sf, 7_700);
    assert_eq!(borrow.borrowed_amount_outside_elevation_groups, 6_600);
    assert!(
        borrow
            .fixed_term_borrow_rollover_config
            .auto_rollover_enabled
    );
    assert!(borrow.fixed_term_borrow_rollover_config.open_term_allowed);
    assert!(
        borrow
            .fixed_term_borrow_rollover_config
            .migration_to_fixed_enabled
    );
    assert_eq!(
        borrow
            .fixed_term_borrow_rollover_config
            .fixed_term_rollover_window_duration_days,
        7
    );
    assert_eq!(
        borrow.fixed_term_borrow_rollover_config.max_borrow_rate_bps,
        1_500
    );
    assert_eq!(
        borrow
            .fixed_term_borrow_rollover_config
            .min_debt_term_seconds,
        3_600
    );
    assert_eq!(borrow.borrowed_amount_at_expiration, 5_500);
    assert_eq!(obligation.borrow_factor_adjusted_debt_value_sf, 1_100);
    assert_eq!(obligation.borrowed_assets_market_value_sf, 2_200);
    assert_eq!(obligation.allowed_borrow_value_sf, 3_300);
    assert_eq!(obligation.unhealthy_borrow_value_sf, 4_400);
    assert_eq!(obligation.elevation_group, 2);
    assert!(obligation.borrowing_disabled);
    assert_eq!(obligation.autodeleverage_target_ltv_pct, 85);
    assert_eq!(obligation.lowest_reserve_deposit_max_ltv_pct, 80);
    assert_eq!(obligation.ownership_transfer_state, 1);
    assert_eq!(obligation.highest_borrow_factor_pct, 125);
    assert_eq!(
        obligation.autodeleverage_margin_call_started_timestamp,
        1_700_000_200
    );
    let order = &obligation.obligation_orders[0];
    assert_eq!(order.condition_threshold_sf, 111);
    assert_eq!(order.opportunity_parameter_sf, 222);
    assert_eq!(order.min_execution_bonus_bps, 10);
    assert_eq!(order.max_execution_bonus_bps, 20);
    assert_eq!(order.condition_type, 1);
    assert_eq!(order.opportunity_type, 2);
    assert_eq!(order.max_borrow_rate_bps, 1_300);
    assert_eq!(order.min_debt_term_seconds, 7_200);
    assert_eq!(
        order.debt_mint_address.as_deref(),
        Some(mint_key.to_string().as_str())
    );
    assert_eq!(
        order.collateral_mint_address.as_deref(),
        Some(reserve_key.to_string().as_str())
    );
    let head = &obligation.head_borrow_order;
    assert_eq!(
        head.debt_liquidity_mint.as_deref(),
        Some(mint_key.to_string().as_str())
    );
    assert_eq!(head.remaining_debt_amount, 333);
    assert_eq!(
        head.filled_debt_destination.as_deref(),
        Some(proposer.to_string().as_str())
    );
    assert_eq!(head.min_debt_term_seconds, 1_800);
    assert_eq!(head.fillable_until_timestamp, 1_700_000_300);
    assert_eq!(head.placed_at_timestamp, 1_700_000_000);
    assert_eq!(head.last_updated_at_timestamp, 1_700_000_010);
    assert_eq!(head.requested_debt_amount, 444);
    assert_eq!(head.max_borrow_rate_bps, 1_200);
    assert!(head.active);
    assert!(head.enable_auto_rollover_on_filled_borrows);
    assert_eq!(obligation.pending_owner, permission.to_string());
}

fn decode_by_account(account: &str, bytes: &[u8]) -> Result<(), DecodeError> {
    match account {
        "market" => decode_market(bytes).map(|_| ()),
        "reserve" => decode_reserve(bytes).map(|_| ()),
        "obligation" => decode_obligation(bytes).map(|_| ()),
        other => panic!("unknown fixture account {other}"),
    }
}

#[test]
fn t11a_wrong_version_vectors_reject_independently() {
    let fixture = layout_fixture();
    let owner = pk(MARKET_7U3);
    let market = pk(MARKET_BTU);
    let reserve = pk(RESERVE_D6Q6);
    let reserve_second = pk(RESERVE_37JK);
    let mint = pk(USDC_MINT);
    let market_data = encode_market_from_fixture(&fixture, &owner);
    let reserve_data = encode_reserve(&reserve, &market, &mint);
    let obligation_data = encode_obligation(&owner, &market, &[reserve, reserve_second], &[mint]);

    let vectors = fixture.get("vectors").get("wrong_version").as_arr();
    assert!(!vectors.is_empty());
    for vector in vectors {
        let id = vector.get("id").as_str();
        let account = vector.get("account").as_str();
        let mut data = match account {
            "market" => market_data.clone(),
            "reserve" => reserve_data.clone(),
            "obligation" => obligation_data.clone(),
            other => panic!("unknown account {other}"),
        };
        let mutation = vector.get("mutation");
        let offset = mutation.get("offset").as_usize();
        let value = mutation.get("value").as_u64();
        match mutation.get("kind").as_str() {
            "u64" => data[offset..offset + 8].copy_from_slice(&value.to_le_bytes()),
            "byte" => data[offset] = u8::try_from(value).unwrap(),
            other => panic!("unknown mutation kind {other}"),
        }
        let error = decode_by_account(account, &data).expect_err(&format!("{id} must be rejected"));
        match vector.get("expected").as_str() {
            "UnsupportedLayout" => assert!(
                matches!(error, DecodeError::UnsupportedLayout { .. }),
                "{id}: unexpected error {error:?}"
            ),
            "InvalidDiscriminator" => assert_eq!(error, DecodeError::InvalidDiscriminator, "{id}"),
            "InvalidField" => assert!(
                matches!(error, DecodeError::InvalidField { .. }),
                "{id}: unexpected error {error:?}"
            ),
            other => panic!("unknown expected error {other}"),
        }
    }
}

#[test]
fn t11a_truncated_vectors_reject_independently() {
    let fixture = layout_fixture();
    let owner = pk(MARKET_7U3);
    let market = pk(MARKET_BTU);
    let reserve = pk(RESERVE_D6Q6);
    let reserve_second = pk(RESERVE_37JK);
    let mint = pk(USDC_MINT);
    let market_data = encode_market_from_fixture(&fixture, &owner);
    let reserve_data = encode_reserve(&reserve, &market, &mint);
    let obligation_data = encode_obligation(&owner, &market, &[reserve, reserve_second], &[mint]);

    let vectors = fixture.get("vectors").get("truncated").as_arr();
    assert!(!vectors.is_empty());
    for vector in vectors {
        let id = vector.get("id").as_str();
        let account = vector.get("account").as_str();
        let length = vector.get("length").as_usize();
        let data = match account {
            "market" => &market_data[..length],
            "reserve" => &reserve_data[..length],
            "obligation" => &obligation_data[..length],
            other => panic!("unknown account {other}"),
        };
        assert_eq!(vector.get("expected_kind").as_str(), "TooShort");
        let expected = vector.get("expected").as_usize();
        let error = decode_by_account(account, data).expect_err(&format!("{id} must be rejected"));
        assert_eq!(
            error,
            DecodeError::TooShort {
                expected,
                actual: length
            },
            "{id}"
        );
    }
}

fn expected_fixed_error(name: &str) -> FixedPointError {
    match name {
        "Overflow" => FixedPointError::Overflow,
        "Underflow" => FixedPointError::Underflow,
        "DivisionByZero" => FixedPointError::DivisionByZero,
        other => panic!("unknown fixed error {other}"),
    }
}

fn run_overflow_vector(fixture: &Json, vector: &Json) -> Result<(), DecodeErrorOrFixed> {
    let inputs = vector.get("inputs");
    let operation = vector.get("operation").as_str();
    if operation == "layout_reserve_mint_decimals" {
        let mut reserve_data = vec![0u8; RESERVE_DATA_LEN];
        reserve_data[..8].copy_from_slice(&RESERVE_DISCRIMINATOR);
        reserve_data[8..16].copy_from_slice(&1u64.to_le_bytes());
        reserve_data[32..64].copy_from_slice(pk(MARKET_7U3).as_ref());
        reserve_data[128..160].copy_from_slice(pk(USDC_MINT).as_ref());
        let offset = fixture_offset(fixture, "reserve", "mint_decimals");
        reserve_data[offset..offset + 8]
            .copy_from_slice(&inputs.get("value").as_u64().to_le_bytes());
        return decode_reserve(&reserve_data)
            .map(|_| ())
            .map_err(DecodeErrorOrFixed::Decode);
    }
    let result = match operation {
        "sf_to_floor_u64" => sf_to_floor_u64(inputs.get("sf").as_u128()).map(|_| ()),
        "sf_to_ceil_u64" => sf_to_ceil_u64(inputs.get("sf").as_u128()).map(|_| ()),
        "sf_to_round_u64" => sf_to_round_u64(inputs.get("sf").as_u128()).map(|_| ()),
        "sf_mul" => sf_mul(inputs.get("a").as_u128(), inputs.get("b").as_u128()).map(|_| ()),
        "sf_mul_int" => {
            sf_mul_int(inputs.get("a").as_u128(), inputs.get("factor").as_u128()).map(|_| ())
        }
        "sf_div" => sf_div(inputs.get("a").as_u128(), inputs.get("b").as_u128()).map(|_| ()),
        "sf_div_ceil" => {
            sf_div_ceil(inputs.get("a").as_u128(), inputs.get("b").as_u128()).map(|_| ())
        }
        "mul_div_ceil_u128" => mul_div_ceil_u128(
            inputs.get("a").as_u128(),
            inputs.get("b").as_u128(),
            inputs.get("c").as_u128(),
        )
        .map(|_| ()),
        "liquidity_sf" => liquidity_sf(
            inputs.get("available").as_u64(),
            inputs.get("borrowed_sf").as_u128(),
            inputs.get("protocol_fee_sf").as_u128(),
            inputs.get("referrer_fee_sf").as_u128(),
            inputs.get("pending_fee_sf").as_u128(),
        )
        .map(|_| ()),
        "accrue_borrow_sf" => accrue_borrow_sf(
            inputs.get("stored_borrowed_sf").as_u128(),
            ScaledFactor::from_u128_sf(inputs.get("account_factor_sf").as_u128()),
            ScaledFactor::from_u128_sf(inputs.get("reserve_factor_sf").as_u128()),
        )
        .map(|_| ()),
        other => panic!("unknown overflow operation {other}"),
    };
    result.map_err(DecodeErrorOrFixed::Fixed)
}

enum DecodeErrorOrFixed {
    Decode(DecodeError),
    Fixed(FixedPointError),
}

#[test]
fn t11a_overflow_vectors_reject_independently() {
    let fixture = layout_fixture();
    let vectors = fixture.get("vectors").get("overflow").as_arr();
    assert!(!vectors.is_empty());
    for vector in vectors {
        let id = vector.get("id").as_str();
        let error = run_overflow_vector(&fixture, vector)
            .expect_err(&format!("{id} must report an overflow-class error"));
        let expected = vector.get("expected").as_str();
        match error {
            DecodeErrorOrFixed::Decode(error) => {
                assert_eq!(expected, "InvalidField", "{id}");
                assert!(
                    matches!(error, DecodeError::InvalidField { .. }),
                    "{id}: unexpected decode error {error:?}"
                );
            }
            DecodeErrorOrFixed::Fixed(error) => {
                assert_eq!(error, expected_fixed_error(expected), "{id}");
            }
        }
        assert!(
            matches!(
                expected,
                "Overflow" | "Underflow" | "DivisionByZero" | "InvalidField"
            ),
            "{id}: unexpected expectation {expected}"
        );
    }
}

#[test]
fn t11a_rounding_vectors_match_vendor_integer_rules() {
    let fixture = layout_fixture();
    let vectors = fixture.get("vectors").get("rounding").as_arr();
    assert!(!vectors.is_empty());
    for vector in vectors {
        let id = vector.get("id").as_str();
        let inputs = vector.get("inputs");
        let operation = vector.get("operation").as_str();
        let result: u128 = match operation {
            "bps_to_sf" => bps_to_sf(u32::try_from(inputs.get("bps").as_u64()).unwrap()).unwrap(),
            "percent_to_sf" => {
                percent_to_sf(u32::try_from(inputs.get("percent").as_u64()).unwrap()).unwrap()
            }
            "sf_to_floor_u64" => u128::from(sf_to_floor_u64(inputs.get("sf").as_u128()).unwrap()),
            "sf_to_ceil_u64" => u128::from(sf_to_ceil_u64(inputs.get("sf").as_u128()).unwrap()),
            "sf_to_round_u64" => u128::from(sf_to_round_u64(inputs.get("sf").as_u128()).unwrap()),
            "sf_mul" => sf_mul(inputs.get("a").as_u128(), inputs.get("b").as_u128()).unwrap(),
            "sf_div" => sf_div(inputs.get("a").as_u128(), inputs.get("b").as_u128()).unwrap(),
            "sf_div_ceil" => {
                sf_div_ceil(inputs.get("a").as_u128(), inputs.get("b").as_u128()).unwrap()
            }
            "sf_mul_int_ratio" => sf_mul_int_ratio(
                inputs.get("a").as_u128(),
                inputs.get("numerator").as_u128(),
                inputs.get("denominator").as_u128(),
            )
            .unwrap(),
            "sf_mul_int_ratio_ceil" => sf_mul_int_ratio_ceil(
                inputs.get("a").as_u128(),
                inputs.get("numerator").as_u128(),
                inputs.get("denominator").as_u128(),
            )
            .unwrap(),
            "sf_to_bps_rounded" => {
                u128::from(sf_to_bps_rounded(inputs.get("sf").as_u128()).unwrap())
            }
            "sf_to_percent_rounded" => {
                u128::from(sf_to_percent_rounded(inputs.get("sf").as_u128()).unwrap())
            }
            "mul_div_u128" => mul_div_u128(
                inputs.get("a").as_u128(),
                inputs.get("b").as_u128(),
                inputs.get("c").as_u128(),
            )
            .unwrap(),
            "mul_div_ceil_u128" => mul_div_ceil_u128(
                inputs.get("a").as_u128(),
                inputs.get("b").as_u128(),
                inputs.get("c").as_u128(),
            )
            .unwrap(),
            "collateral_to_liquidity_atoms" => collateral_to_liquidity_atoms(
                inputs.get("certificate").as_u64(),
                inputs.get("liquidity_sf").as_u128(),
                inputs.get("collateral_supply").as_u64(),
            )
            .unwrap(),
            "collateral_to_liquidity_ceil_atoms" => u128::from(
                collateral_to_liquidity_ceil_atoms(
                    inputs.get("certificate").as_u64(),
                    inputs.get("liquidity_sf").as_u128(),
                    inputs.get("collateral_supply").as_u64(),
                )
                .unwrap(),
            ),
            other => panic!("unknown rounding operation {other}"),
        };
        assert_eq!(result.to_string(), vector.get("expected").as_str(), "{id}");
    }
    // Sanity-check the fixture's scale constant against the private constant.
    assert_eq!(SCALE_SF, 1u128 << 60);
}
