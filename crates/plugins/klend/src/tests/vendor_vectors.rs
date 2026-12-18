//! Offline fixed vectors and property/roundtrip checks derived from the
//! vendored KLend release/v1.28.1 seed and account-layout logic.

use kamino_agent_data::shapes::WalletAddress;
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;

use crate::collateral::{
    ReservePdaScheme, derive_lending_market_authority, derive_referrer_token_state,
    derive_reserve_pdas, derive_user_metadata_pda, derive_vanilla_obligation_pda,
};
use crate::fixed::WideUint;
use crate::layout::{
    OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
    USER_METADATA_DATA_LEN, USER_METADATA_DISCRIMINATOR, decode_obligation, decode_reserve,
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
