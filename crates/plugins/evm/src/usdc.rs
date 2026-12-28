//! Native USDC identity checks for one EVM profile.
//!
//! A token is accepted only when its contract address is the profile's exact
//! native USDC address, its symbol claim is `USDC` and its decimals are six.
//! Bridged USDC.e, wrapped tokens and same-symbol fake tokens at any other
//! address are rejected before any approval, burn or receive call is built.

use uniclaviger_data::bridge::{EvmAddress, MAX_USDC_DECIMALS, NativeUsdcAsset};

use crate::{EvmError, EvmProfile};

/// Check that an address is exactly this profile's native USDC contract.
pub fn verify_native_usdc_address(
    profile: &EvmProfile,
    address: &EvmAddress,
) -> Result<(), EvmError> {
    profile.verify_native_usdc_address(address)
}

/// Check a checked bridge asset against the profile chain and native USDC
/// address.
pub fn verify_native_usdc_asset(
    profile: &EvmProfile,
    asset: &NativeUsdcAsset,
) -> Result<(), EvmError> {
    profile.verify_native_usdc(asset)
}

/// Check observed ERC-20 identity facts against the profile. The symbol claim
/// can never substitute for the exact native USDC address.
pub fn verify_native_usdc_token(
    profile: &EvmProfile,
    address: &EvmAddress,
    symbol: &str,
    decimals: u8,
) -> Result<(), EvmError> {
    profile.verify_native_usdc_address(address)?;
    if symbol != "USDC" || decimals != MAX_USDC_DECIMALS {
        return Err(EvmError::WrongAsset);
    }
    Ok(())
}
