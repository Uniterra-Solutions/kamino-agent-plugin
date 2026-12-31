#![allow(dead_code)]

//! Private T44 V2 Farm meta rules.
//!
//! Derives the exact three V2 main-instruction Farm slots from the complete
//! action and target reserve configuration:
//! - deposit/withdraw (Collateral): non-empty `farm_collateral` adds writable
//!   non-signer UserState (PDA `[b"user", FarmState, obligation]`), writable
//!   non-signer FarmState, readonly Farms program; empty keeps two readonly
//!   KLend program placeholders plus the readonly Farms program;
//! - repay/borrow (Debt): target debt farm must be empty (T41/T42 rejection),
//!   so the three slots are always the two readonly KLend placeholders plus
//!   Farms program; a configured collateral farm is ignored for this CPI;
//! - single-sided/split/swapped/duplicate/extra/alias/wrong-flag slots are
//!   rejected by the shared validator.

use std::str::FromStr;

use solana_pubkey::Pubkey;
use uniclaviger_data::position::PositionAction;
use uniclaviger_data::shapes::AccountId;
use uniclaviger_data::write::{AccountMetaPlan, WriteErrorCode};

use crate::collateral::position_farm::{ContractFailure, FarmConfig, farm_sync_enabled};
pub(crate) use crate::layout::farm_layout::FarmSide;
use crate::layout::farm_layout::{derive_user_state as derive_farm_user_state, farms_program_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FarmMetaError {
    TargetDebtFarmUnsupported,
    InvalidFarmState,
    InvalidFarmPair,
    FoldedOrAliasedFarm,
    SingleSidedPlaceholder,
    InvalidFlags,
    InvalidFarmsProgram,
    ExtraAccount,
}

impl FarmMetaError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::TargetDebtFarmUnsupported => "target_debt_farm_unsupported",
            Self::InvalidFarmState => "invalid_farm_state",
            Self::InvalidFarmPair => "invalid_farm_pair",
            Self::FoldedOrAliasedFarm => "folded_or_aliased_farm",
            Self::SingleSidedPlaceholder => "single_sided_placeholder",
            Self::InvalidFlags => "invalid_flags",
            Self::InvalidFarmsProgram => "invalid_farms_program",
            Self::ExtraAccount => "extra_account",
        }
    }

    pub(crate) const fn write_error(self) -> WriteErrorCode {
        match self {
            Self::TargetDebtFarmUnsupported => WriteErrorCode::UnsupportedOperation,
            other => {
                let _ = other.as_str();
                WriteErrorCode::ContractViolation
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct V2FarmMetas {
    pub(crate) configured: bool,
    pub(crate) user_state: Option<Pubkey>,
    pub(crate) farm_state: Option<Pubkey>,
    pub(crate) farms_program: Pubkey,
}

impl V2FarmMetas {
    pub(crate) fn placeholder(klend_program: &Pubkey) -> Self {
        let _ = klend_program;
        Self {
            configured: false,
            user_state: None,
            farm_state: None,
            farms_program: farms_program_key(),
        }
    }

    pub(crate) fn user_state_slot(&self, klend_program: &Pubkey) -> Pubkey {
        self.user_state.unwrap_or(*klend_program)
    }

    pub(crate) fn farm_state_slot(&self, klend_program: &Pubkey) -> Pubkey {
        self.farm_state.unwrap_or(*klend_program)
    }

    pub(crate) fn account_metas(
        &self,
        klend_program: &Pubkey,
    ) -> Result<[AccountMetaPlan; 3], WriteErrorCode> {
        let user_state = self.user_state_slot(klend_program);
        let farm_state = self.farm_state_slot(klend_program);
        let writable = self.configured;
        let build = |key: Pubkey, signer: bool, writable: bool| {
            AccountMetaPlan::new(AccountId::new(key.to_string()), signer, writable)
                .map_err(|_| WriteErrorCode::ContractViolation)
        };
        Ok([
            build(user_state, false, writable)?,
            build(farm_state, false, writable)?,
            build(self.farms_program, false, false)?,
        ])
    }
}

/// Derive the three V2 Farm slots from action + target reserve configs and
/// reject unsupported/aliased values before any instruction exists.
pub(crate) fn derive_v2_farm_metas(
    action: PositionAction,
    collateral_farm: Option<&str>,
    debt_farm: Option<&str>,
    obligation: &Pubkey,
    klend_program: &Pubkey,
    sensitive: &[Pubkey],
) -> Result<V2FarmMetas, FarmMetaError> {
    let config = FarmConfig::from_presence(collateral_farm.is_some(), debt_farm.is_some());
    let sync_enabled =
        farm_sync_enabled(action, true, config).map_err(|failure| match failure {
            ContractFailure::TargetDebtFarmUnsupported => FarmMetaError::TargetDebtFarmUnsupported,
            _ => FarmMetaError::InvalidFarmState,
        })?;
    let side = FarmSide::for_action(action);
    let farms_program = farms_program_key();
    let aliases_sensitive = |key: &Pubkey| {
        *key == Pubkey::default()
            || *key == *klend_program
            || *key == farms_program
            || *key == *obligation
            || sensitive.iter().any(|entry| entry == key)
    };
    if !sync_enabled {
        return Ok(V2FarmMetas::placeholder(klend_program));
    }
    match side {
        FarmSide::Collateral => match collateral_farm {
            None => Ok(V2FarmMetas::placeholder(klend_program)),
            Some(farm_text) => {
                let farm_state =
                    Pubkey::from_str(farm_text).map_err(|_| FarmMetaError::InvalidFarmState)?;
                if aliases_sensitive(&farm_state) {
                    return Err(FarmMetaError::FoldedOrAliasedFarm);
                }
                let user_state = derive_farm_user_state(&farms_program, &farm_state, obligation).0;
                if user_state == farm_state || aliases_sensitive(&user_state) {
                    return Err(FarmMetaError::FoldedOrAliasedFarm);
                }
                Ok(V2FarmMetas {
                    configured: true,
                    user_state: Some(user_state),
                    farm_state: Some(farm_state),
                    farms_program,
                })
            }
        },
        // Target debt Farm config is rejected above; a collateral Farm config
        // on a Debt action does not participate in this V2 CPI.
        FarmSide::Debt => Ok(V2FarmMetas::placeholder(klend_program)),
    }
}

/// Validate one V2 main instruction's three Farm slots: either both writable
/// non-signer Farm accounts with exact PDA/bump relation + readonly Farms
/// program, or both readonly KLend placeholders + readonly Farms program.
pub(crate) fn validate_v2_farm_accounts(
    action: PositionAction,
    accounts: &[AccountMetaPlan],
    obligation: &Pubkey,
    klend_program: &Pubkey,
    sensitive: &[Pubkey],
) -> Result<(), FarmMetaError> {
    if accounts.len() != 3 {
        return Err(FarmMetaError::ExtraAccount);
    }
    let user_state = accounts[0].address();
    let farm_state = accounts[1].address();
    let farms_program_account = &accounts[2];
    let expected_farms = farms_program_key();
    if farms_program_account.address().as_str() != expected_farms.to_string()
        || farms_program_account.is_signer()
        || farms_program_account.is_writable()
    {
        return Err(FarmMetaError::InvalidFarmsProgram);
    }
    let user_placeholder = user_state.as_str() == klend_program.to_string();
    let farm_placeholder = farm_state.as_str() == klend_program.to_string();
    if user_placeholder || farm_placeholder {
        if !(user_placeholder && farm_placeholder) {
            return Err(FarmMetaError::SingleSidedPlaceholder);
        }
        if accounts[0].is_signer()
            || accounts[0].is_writable()
            || accounts[1].is_signer()
            || accounts[1].is_writable()
        {
            return Err(FarmMetaError::InvalidFlags);
        }
        return Ok(());
    }
    if FarmSide::for_action(action) == FarmSide::Debt {
        return Err(FarmMetaError::TargetDebtFarmUnsupported);
    }
    if accounts[0].is_signer()
        || accounts[1].is_signer()
        || !accounts[0].is_writable()
        || !accounts[1].is_writable()
    {
        return Err(FarmMetaError::InvalidFlags);
    }
    if user_state == farm_state {
        return Err(FarmMetaError::FoldedOrAliasedFarm);
    }
    let farm_key =
        Pubkey::from_str(farm_state.as_str()).map_err(|_| FarmMetaError::InvalidFarmState)?;
    let user_key =
        Pubkey::from_str(user_state.as_str()).map_err(|_| FarmMetaError::InvalidFarmPair)?;
    let expected_user = derive_farm_user_state(&expected_farms, &farm_key, obligation).0;
    if user_key != expected_user {
        return Err(FarmMetaError::InvalidFarmPair);
    }
    if farm_key == Pubkey::default()
        || farm_key == *klend_program
        || farm_key == expected_farms
        || farm_key == *obligation
        || sensitive.contains(&farm_key)
        || user_key == *obligation
        || sensitive.contains(&user_key)
    {
        return Err(FarmMetaError::FoldedOrAliasedFarm);
    }
    Ok(())
}
