#![allow(dead_code)]

//! Private T42 KLend Farms layout contract.
//!
//! Pure byte/offset decoding and relation checks for the two Farms program
//! accounts used by the stale/Farm extension: `FarmState` (8336 bytes) and
//! `UserState` (920 bytes). No public DTO, constructor or shared shape is
//! introduced; callers map every layout/relation failure to an existing fixed
//! `PositionError` code.

use kamino_agent_data::position::PositionAction;
use solana_pubkey::Pubkey;

/// Fixed Farms program id (`FarmsPZp...`).
pub(crate) const FARMS_PROGRAM_BYTES: [u8; 32] = [
    216, 176, 16, 23, 99, 211, 229, 31, 18, 110, 97, 86, 222, 133, 222, 140, 97, 48, 89, 184, 68,
    104, 208, 218, 63, 232, 162, 162, 37, 28, 199, 1,
];
/// Owner of the executable Farms program account (BPFLoaderUpgradeable).
pub(crate) const FARMS_PROGRAM_OWNER_BYTES: [u8; 32] = [
    2, 168, 246, 145, 78, 136, 161, 176, 226, 16, 21, 62, 247, 99, 174, 43, 0, 194, 185, 61, 22,
    193, 36, 210, 192, 83, 122, 16, 4, 128, 0, 0,
];
/// Upgradeable loader program account payload length.
pub(crate) const FARMS_PROGRAM_DATA_LEN: usize = 36;
/// Secondary delegate authority observed on both configured T40 FarmStates
/// (`farmen1...`); primary delegate authority must always be the market PDA.
pub(crate) const FARMS_SECOND_DELEGATED_AUTHORITY_BYTES: [u8; 32] = [
    9, 226, 90, 174, 67, 114, 88, 28, 121, 95, 168, 131, 141, 110, 7, 11, 181, 5, 86, 240, 101,
    131, 123, 149, 181, 204, 49, 28, 63, 186, 12, 95,
];

pub(crate) const FARM_STATE_LEN: usize = 8_336;
pub(crate) const USER_STATE_LEN: usize = 920;
pub(crate) const FARM_STATE_DISCRIMINATOR: [u8; 8] =
    [0xc6, 0x66, 0xd8, 0x4a, 0x3f, 0x42, 0xa3, 0xbe];
pub(crate) const USER_STATE_DISCRIMINATOR: [u8; 8] =
    [0x48, 0xb1, 0x55, 0xf9, 0x4c, 0xa7, 0xba, 0x7e];

/// Account layout offsets of kfarms 1.5.1 (`c2141a4`) zero-copy structs,
/// including the 8-byte Anchor discriminator at offset 0.
pub(crate) const FARM_NUM_REWARD_TOKENS_OFFSET: usize = 7_232;
pub(crate) const FARM_TOTAL_STAKED_AMOUNT_OFFSET: usize = 7_248;
pub(crate) const FARM_VAULTS_AUTHORITY_OFFSET: usize = 7_288;
pub(crate) const FARM_VAULTS_AUTHORITY_BUMP_OFFSET: usize = 7_320;
pub(crate) const FARM_DELEGATE_AUTHORITY_OFFSET: usize = 7_328;
pub(crate) const FARM_TIME_UNIT_OFFSET: usize = 7_360;
pub(crate) const FARM_FROZEN_OFFSET: usize = 7_361;
pub(crate) const FARM_DELEGATED_OFFSET: usize = 7_362;
pub(crate) const FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET: usize = 7_408;
pub(crate) const FARM_TOTAL_PENDING_STAKE_SCALED_OFFSET: usize = 7_424;
pub(crate) const FARM_SECOND_DELEGATED_AUTHORITY_OFFSET: usize = 7_712;

pub(crate) const USER_FARM_STATE_OFFSET: usize = 16;
pub(crate) const USER_OWNER_OFFSET: usize = 48;
pub(crate) const USER_DELEGATED_OFFSET: usize = 80;
pub(crate) const USER_ACTIVE_STAKE_SCALED_OFFSET: usize = 408;
pub(crate) const USER_BUMP_OFFSET: usize = 472;
pub(crate) const USER_DELEGATEE_OFFSET: usize = 480;
pub(crate) const USER_LAST_STAKE_TS_OFFSET: usize = 512;

/// Private V2 operation side (`architecture §15.2`): derived from the full
/// action only; deposit/withdraw = Collateral(0), repay/borrow = Debt(1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FarmSide {
    Collateral,
    Debt,
}

impl FarmSide {
    pub(crate) const ALL: [Self; 2] = [Self::Collateral, Self::Debt];

    pub(crate) fn for_action(action: PositionAction) -> Self {
        match action {
            PositionAction::Deposit(_) | PositionAction::Withdraw(_) => Self::Collateral,
            PositionAction::Repay(_) | PositionAction::Borrow(_) => Self::Debt,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Collateral => "collateral",
            Self::Debt => "debt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FarmLayoutError {
    Length,
    Discriminator,
    InvalidFlag,
    InvalidTimeUnit,
    TooManyRewardTokens,
    FrozenFarm,
    FarmNotDelegated,
    AuthorityPda,
    AuthorityBump,
    DelegateAuthority,
    SecondaryDelegate,
    Totals,
    UserStatePda,
    UserStateBump,
    UserFarmState,
    UserOwner,
    UserNotDelegated,
    UserDelegatee,
    ActiveStakeOverflow,
    InvalidAddress,
}

impl FarmLayoutError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Discriminator => "discriminator",
            Self::InvalidFlag => "invalid_flag",
            Self::InvalidTimeUnit => "invalid_time_unit",
            Self::TooManyRewardTokens => "too_many_reward_tokens",
            Self::FrozenFarm => "frozen_farm",
            Self::FarmNotDelegated => "farm_not_delegated",
            Self::AuthorityPda => "authority_pda",
            Self::AuthorityBump => "authority_bump",
            Self::DelegateAuthority => "delegate_authority",
            Self::SecondaryDelegate => "secondary_delegate",
            Self::Totals => "totals",
            Self::UserStatePda => "user_state_pda",
            Self::UserStateBump => "user_state_bump",
            Self::UserFarmState => "user_farm_state",
            Self::UserOwner => "user_owner",
            Self::UserNotDelegated => "user_not_delegated",
            Self::UserDelegatee => "user_delegatee",
            Self::ActiveStakeOverflow => "active_stake_overflow",
            Self::InvalidAddress => "invalid_address",
        }
    }
}

fn pubkey_at(data: &[u8], offset: usize) -> Result<Pubkey, FarmLayoutError> {
    let bytes: [u8; 32] = data
        .get(offset..offset + 32)
        .ok_or(FarmLayoutError::Length)?
        .try_into()
        .map_err(|_| FarmLayoutError::Length)?;
    Ok(Pubkey::new_from_array(bytes))
}

fn u64_at(data: &[u8], offset: usize) -> Result<u64, FarmLayoutError> {
    let bytes: [u8; 8] = data
        .get(offset..offset + 8)
        .ok_or(FarmLayoutError::Length)?
        .try_into()
        .map_err(|_| FarmLayoutError::Length)?;
    Ok(u64::from_le_bytes(bytes))
}

fn u128_at(data: &[u8], offset: usize) -> Result<u128, FarmLayoutError> {
    let bytes: [u8; 16] = data
        .get(offset..offset + 16)
        .ok_or(FarmLayoutError::Length)?
        .try_into()
        .map_err(|_| FarmLayoutError::Length)?;
    Ok(u128::from_le_bytes(bytes))
}

fn byte_at(data: &[u8], offset: usize) -> Result<u8, FarmLayoutError> {
    data.get(offset).copied().ok_or(FarmLayoutError::Length)
}

fn bool_at(data: &[u8], offset: usize) -> Result<bool, FarmLayoutError> {
    match byte_at(data, offset)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FarmLayoutError::InvalidFlag),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedFarmState {
    pub(crate) num_reward_tokens: u64,
    pub(crate) total_staked_amount: u64,
    pub(crate) farm_vaults_authority: Pubkey,
    pub(crate) farm_vaults_authority_bump: u64,
    pub(crate) delegate_authority: Pubkey,
    pub(crate) time_unit: u8,
    pub(crate) is_farm_frozen: bool,
    pub(crate) is_farm_delegated: bool,
    pub(crate) total_active_stake_scaled: u128,
    pub(crate) total_pending_stake_scaled: u128,
    pub(crate) second_delegated_authority: Pubkey,
}

pub(crate) fn decode_farm_state(data: &[u8]) -> Result<DecodedFarmState, FarmLayoutError> {
    if data.len() != FARM_STATE_LEN {
        return Err(FarmLayoutError::Length);
    }
    if data[..8] != FARM_STATE_DISCRIMINATOR {
        return Err(FarmLayoutError::Discriminator);
    }
    let time_unit = byte_at(data, FARM_TIME_UNIT_OFFSET)?;
    if time_unit > 1 {
        return Err(FarmLayoutError::InvalidTimeUnit);
    }
    Ok(DecodedFarmState {
        num_reward_tokens: u64_at(data, FARM_NUM_REWARD_TOKENS_OFFSET)?,
        total_staked_amount: u64_at(data, FARM_TOTAL_STAKED_AMOUNT_OFFSET)?,
        farm_vaults_authority: pubkey_at(data, FARM_VAULTS_AUTHORITY_OFFSET)?,
        farm_vaults_authority_bump: u64_at(data, FARM_VAULTS_AUTHORITY_BUMP_OFFSET)?,
        delegate_authority: pubkey_at(data, FARM_DELEGATE_AUTHORITY_OFFSET)?,
        time_unit,
        is_farm_frozen: bool_at(data, FARM_FROZEN_OFFSET)?,
        is_farm_delegated: bool_at(data, FARM_DELEGATED_OFFSET)?,
        total_active_stake_scaled: u128_at(data, FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET)?,
        total_pending_stake_scaled: u128_at(data, FARM_TOTAL_PENDING_STAKE_SCALED_OFFSET)?,
        second_delegated_authority: pubkey_at(data, FARM_SECOND_DELEGATED_AUTHORITY_OFFSET)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedUserState {
    pub(crate) farm_state: Pubkey,
    pub(crate) owner: Pubkey,
    pub(crate) is_farm_delegated: bool,
    pub(crate) active_stake_scaled: u128,
    pub(crate) bump: u64,
    pub(crate) delegatee: Pubkey,
    pub(crate) last_stake_ts: u64,
}

pub(crate) fn decode_user_state(data: &[u8]) -> Result<DecodedUserState, FarmLayoutError> {
    if data.len() != USER_STATE_LEN {
        return Err(FarmLayoutError::Length);
    }
    if data[..8] != USER_STATE_DISCRIMINATOR {
        return Err(FarmLayoutError::Discriminator);
    }
    Ok(DecodedUserState {
        farm_state: pubkey_at(data, USER_FARM_STATE_OFFSET)?,
        owner: pubkey_at(data, USER_OWNER_OFFSET)?,
        is_farm_delegated: bool_at(data, USER_DELEGATED_OFFSET)?,
        active_stake_scaled: u128_at(data, USER_ACTIVE_STAKE_SCALED_OFFSET)?,
        bump: u64_at(data, USER_BUMP_OFFSET)?,
        delegatee: pubkey_at(data, USER_DELEGATEE_OFFSET)?,
        last_stake_ts: u64_at(data, USER_LAST_STAKE_TS_OFFSET)?,
    })
}

pub(crate) fn farms_program_key() -> Pubkey {
    Pubkey::new_from_array(FARMS_PROGRAM_BYTES)
}

pub(crate) fn farms_program_owner_key() -> Pubkey {
    Pubkey::new_from_array(FARMS_PROGRAM_OWNER_BYTES)
}

pub(crate) fn farms_second_delegated_authority_key() -> Pubkey {
    Pubkey::new_from_array(FARMS_SECOND_DELEGATED_AUTHORITY_BYTES)
}

pub(crate) fn derive_user_state(
    farms_program: &Pubkey,
    farm_state: &Pubkey,
    obligation: &Pubkey,
) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[b"user", farm_state.as_ref(), obligation.as_ref()],
        farms_program,
    )
}

pub(crate) fn derive_farm_vaults_authority(
    farms_program: &Pubkey,
    farm_state: &Pubkey,
) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"authority", farm_state.as_ref()], farms_program)
}

pub(crate) fn derive_market_authority(klend_program: &Pubkey, market: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"lma", market.as_ref()], klend_program)
}

/// Facts retained after a complete B validation for later refresh/metas/receipt
/// slices. Every field is the raw value observed at B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedFarmState {
    pub(crate) address: Pubkey,
    pub(crate) farm_vaults_authority: Pubkey,
    pub(crate) farm_vaults_authority_bump: u8,
    pub(crate) delegate_authority: Pubkey,
    pub(crate) second_delegated_authority: Pubkey,
    pub(crate) total_staked_amount: u64,
    pub(crate) total_active_stake_scaled: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedUserState {
    pub(crate) address: Pubkey,
    pub(crate) farm_state: Pubkey,
    pub(crate) owner: Pubkey,
    pub(crate) delegatee: Pubkey,
    pub(crate) bump: u8,
    pub(crate) active_stake_scaled: u128,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FarmEvidence {
    pub(crate) extension_active: bool,
    pub(crate) farms_program: Option<Pubkey>,
    pub(crate) payer_wallet: Option<Pubkey>,
    pub(crate) target_farm_state: Option<VerifiedFarmState>,
    pub(crate) non_target_farm_states: Vec<VerifiedFarmState>,
    pub(crate) target_user_state: Option<VerifiedUserState>,
}

/// Validate the decoded FarmState against its on-chain key, the KLend market
/// authority, the Farms program authority PDA/bump and the two consistency/
/// shape rules required by architecture §15.2.
pub(crate) fn validate_farm_state_relations(
    facts: &DecodedFarmState,
    farm_state: &Pubkey,
    market_authority: &Pubkey,
    farms_program: &Pubkey,
) -> Result<VerifiedFarmState, FarmLayoutError> {
    if facts.num_reward_tokens > 10 {
        return Err(FarmLayoutError::TooManyRewardTokens);
    }
    if facts.is_farm_frozen {
        return Err(FarmLayoutError::FrozenFarm);
    }
    if !facts.is_farm_delegated {
        return Err(FarmLayoutError::FarmNotDelegated);
    }
    let (derived_authority, derived_bump) = derive_farm_vaults_authority(farms_program, farm_state);
    if facts.farm_vaults_authority != derived_authority {
        return Err(FarmLayoutError::AuthorityPda);
    }
    if facts.farm_vaults_authority_bump != u64::from(derived_bump) {
        return Err(FarmLayoutError::AuthorityBump);
    }
    if facts.delegate_authority != *market_authority {
        return Err(FarmLayoutError::DelegateAuthority);
    }
    let allowed_secondary = Pubkey::default();
    let allowed_secondary_market = *market_authority;
    let allowed_observed = farms_second_delegated_authority_key();
    if facts.second_delegated_authority != allowed_secondary
        && facts.second_delegated_authority != allowed_secondary_market
        && facts.second_delegated_authority != allowed_observed
    {
        return Err(FarmLayoutError::SecondaryDelegate);
    }
    if facts.total_active_stake_scaled > u128::from(u64::MAX)
        || facts.total_active_stake_scaled != u128::from(facts.total_staked_amount)
    {
        return Err(FarmLayoutError::Totals);
    }
    Ok(VerifiedFarmState {
        address: *farm_state,
        farm_vaults_authority: facts.farm_vaults_authority,
        farm_vaults_authority_bump: derived_bump,
        delegate_authority: facts.delegate_authority,
        second_delegated_authority: facts.second_delegated_authority,
        total_staked_amount: facts.total_staked_amount,
        total_active_stake_scaled: facts.total_active_stake_scaled,
    })
}

/// Validate the decoded UserState against its derived PDA/bump, expected
/// FarmState/wallet/obligation identities, delegated flag and stake range.
pub(crate) fn validate_user_state_relations(
    facts: &DecodedUserState,
    user_state: &Pubkey,
    expected_farm_state: &Pubkey,
    expected_owner: &Pubkey,
    obligation: &Pubkey,
    farms_program: &Pubkey,
) -> Result<VerifiedUserState, FarmLayoutError> {
    let (derived_user, derived_bump) =
        derive_user_state(farms_program, expected_farm_state, obligation);
    if *user_state != derived_user {
        return Err(FarmLayoutError::UserStatePda);
    }
    if facts.bump != u64::from(derived_bump) {
        return Err(FarmLayoutError::UserStateBump);
    }
    if facts.farm_state != *expected_farm_state {
        return Err(FarmLayoutError::UserFarmState);
    }
    if facts.owner != *expected_owner {
        return Err(FarmLayoutError::UserOwner);
    }
    if !facts.is_farm_delegated {
        return Err(FarmLayoutError::UserNotDelegated);
    }
    if facts.delegatee != *obligation {
        return Err(FarmLayoutError::UserDelegatee);
    }
    if facts.active_stake_scaled > u128::from(u64::MAX) {
        return Err(FarmLayoutError::ActiveStakeOverflow);
    }
    Ok(VerifiedUserState {
        address: *user_state,
        farm_state: facts.farm_state,
        owner: facts.owner,
        delegatee: facts.delegatee,
        bump: derived_bump,
        active_stake_scaled: facts.active_stake_scaled,
    })
}
