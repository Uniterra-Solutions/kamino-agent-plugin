//! Native USDC identity validation for one EVM profile.
//!
//! A token is accepted only when its contract address is the profile's exact
//! native USDC address, its symbol claim is `USDC` and its decimals are six.
//! Bridged USDC.e, wrapped tokens and same-symbol fake tokens at any other
//! address are rejected before any approval, burn or receive call is built.
//! ValidateAsset is the single public operation answering these checks.

use uniclaviger_data::bridge::{EvmAddress, MAX_USDC_DECIMALS, NativeUsdcAsset};
use uniclaviger_kernel::machine;

use crate::{EvmError, EvmProfile};

machine! {
    /// ValidateAsset operation: accept only the profile's exact native USDC
    /// address (and, for observed ERC-20 facts, the `USDC` symbol and six
    /// decimals). Every other cell is an explicit reject returning `None` with
    /// no self-loop.
    pub validate_asset_flow {
        initial: Requested;
        states { Requested, Checking, Finalizing }
        terminal { Valid, WrongAsset, ProfileMismatch }
        events {
            Begin, Accepted, AssetRejected, ProfileRejected,
            ReachValid, ReachWrongAsset, ReachProfileMismatch
        }
        open {}
        transitions {
            Requested { Begin => Checking }
            Checking {
                Accepted => Finalizing,
                AssetRejected => Finalizing,
                ProfileRejected => Finalizing,
            }
            Finalizing {
                ReachValid => Valid,
                ReachWrongAsset => WrongAsset,
                ReachProfileMismatch => ProfileMismatch,
            }
        }
        reject {
            Requested {
                Accepted, AssetRejected, ProfileRejected, ReachValid,
                ReachWrongAsset, ReachProfileMismatch
            }
            Checking { Begin, ReachValid, ReachWrongAsset, ReachProfileMismatch }
            Finalizing { Begin, Accepted, AssetRejected, ProfileRejected }
        }
    }
}

/// Declared input for the ValidateAsset operation.
#[derive(Debug, Clone)]
pub enum ValidateAssetInput<'a> {
    Address {
        profile: &'static EvmProfile,
        address: EvmAddress,
    },
    Asset {
        profile: &'static EvmProfile,
        asset: &'a NativeUsdcAsset,
    },
    Token {
        profile: &'static EvmProfile,
        address: EvmAddress,
        symbol: &'a str,
        decimals: u8,
    },
}

/// ValidateAsset answer: Valid or named WrongAsset/ProfileMismatch refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidateAssetOutcome {
    Valid,
    WrongAsset,
    ProfileMismatch,
}

impl ValidateAssetOutcome {
    pub fn terminal_state(&self) -> validate_asset_flow::State {
        match self {
            Self::Valid => validate_asset_flow::State::Valid,
            Self::WrongAsset => validate_asset_flow::State::WrongAsset,
            Self::ProfileMismatch => validate_asset_flow::State::ProfileMismatch,
        }
    }

    pub fn into_result(self) -> Result<(), EvmError> {
        match self {
            Self::Valid => Ok(()),
            Self::WrongAsset => Err(EvmError::WrongAsset),
            Self::ProfileMismatch => Err(EvmError::ProfileMismatch),
        }
    }
}

fn check_asset(input: &ValidateAssetInput<'_>) -> Result<(), EvmError> {
    match input {
        ValidateAssetInput::Address { profile, address } => {
            profile.verify_native_usdc_address(address)
        }
        ValidateAssetInput::Asset { profile, asset } => profile.verify_native_usdc(asset),
        ValidateAssetInput::Token {
            profile,
            address,
            symbol,
            decimals,
        } => {
            profile.verify_native_usdc_address(address)?;
            if *symbol != "USDC" || *decimals != MAX_USDC_DECIMALS {
                return Err(EvmError::WrongAsset);
            }
            Ok(())
        }
    }
}

/// The single public ValidateAsset operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ValidateAssetTask;

impl ValidateAssetTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ValidateAssetInput<'_>) -> ValidateAssetOutcome {
        let mut state = validate_asset_flow::State::Requested
            .step(validate_asset_flow::Event::Begin)
            .expect("validate_asset_flow accepts Begin from Requested");
        match check_asset(&input) {
            Ok(()) => {
                state = state
                    .step(validate_asset_flow::Event::Accepted)
                    .expect("validate_asset_flow declares accepted asset");
                let terminal = state
                    .step(validate_asset_flow::Event::ReachValid)
                    .expect("validate_asset_flow reaches Valid");
                debug_assert_eq!(terminal, validate_asset_flow::State::Valid);
                ValidateAssetOutcome::Valid
            }
            Err(EvmError::ProfileMismatch) => {
                state = state
                    .step(validate_asset_flow::Event::ProfileRejected)
                    .expect("validate_asset_flow declares profile mismatch");
                let terminal = state
                    .step(validate_asset_flow::Event::ReachProfileMismatch)
                    .expect("validate_asset_flow reaches ProfileMismatch");
                debug_assert_eq!(terminal, validate_asset_flow::State::ProfileMismatch);
                ValidateAssetOutcome::ProfileMismatch
            }
            Err(_) => {
                state = state
                    .step(validate_asset_flow::Event::AssetRejected)
                    .expect("validate_asset_flow declares rejected asset");
                let terminal = state
                    .step(validate_asset_flow::Event::ReachWrongAsset)
                    .expect("validate_asset_flow reaches WrongAsset");
                debug_assert_eq!(terminal, validate_asset_flow::State::WrongAsset);
                ValidateAssetOutcome::WrongAsset
            }
        }
    }
}
