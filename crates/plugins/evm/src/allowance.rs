//! Native USDC allowance reading, required-amount approval decisions and R11
//! residual allowance reporting.
//!
//! Approval is proposed only when the current allowance is below the amount
//! required for this single step, only for the profile's designated CCTP
//! spender and only for exactly that required amount. Infinite or larger
//! approvals are unrepresentable. A sufficient allowance is skipped. Residual
//! allowance after a successful approval is reported with risk guidance and
//! manual revocation instructions; the plugin never revokes automatically.

use uniclaviger_data::bridge::{BridgeChain, EvmAddress, MAX_BRIDGE_USDC_BASE_UNITS, UsdcAmount};

use crate::calldata::{EvmCall, EvmU256, build_approve_call};
use crate::encode::decode_hex_data;
use crate::{EvmError, EvmProfile};

/// One observed allowance for owner/spender on the profile's native USDC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowanceObservation {
    chain: BridgeChain,
    owner: EvmAddress,
    spender: EvmAddress,
    token: EvmAddress,
    allowance: EvmU256,
}

impl AllowanceObservation {
    pub(crate) fn new(
        profile: &EvmProfile,
        owner: EvmAddress,
        spender: EvmAddress,
        allowance: EvmU256,
    ) -> Result<Self, EvmError> {
        profile.verify_spender(&spender)?;
        Ok(Self {
            chain: profile.chain(),
            owner,
            spender,
            token: profile.native_usdc(),
            allowance,
        })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn owner(&self) -> &EvmAddress {
        &self.owner
    }

    pub fn spender(&self) -> &EvmAddress {
        &self.spender
    }

    pub fn token(&self) -> &EvmAddress {
        &self.token
    }

    pub fn allowance(&self) -> EvmU256 {
        self.allowance
    }
}

/// Required-amount approval decision for one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllowanceDecision {
    /// Current allowance already covers the step; approval is skipped.
    Sufficient {
        observation: AllowanceObservation,
        required: EvmU256,
    },
    /// Approval is required for exactly this step's amount and spender.
    ApproveRequired {
        observation: AllowanceObservation,
        required: EvmU256,
        call: EvmCall,
    },
}

impl AllowanceDecision {
    pub fn approval_required(&self) -> bool {
        matches!(self, Self::ApproveRequired { .. })
    }

    pub fn observation(&self) -> &AllowanceObservation {
        match self {
            Self::Sufficient { observation, .. } | Self::ApproveRequired { observation, .. } => {
                observation
            }
        }
    }

    pub fn required(&self) -> EvmU256 {
        match self {
            Self::Sufficient { required, .. } | Self::ApproveRequired { required, .. } => *required,
        }
    }

    pub fn approve_call(&self) -> Option<&EvmCall> {
        match self {
            Self::Sufficient { .. } => None,
            Self::ApproveRequired { call, .. } => Some(call),
        }
    }
}

/// Decode one 32-byte `eth_call` result word for `allowance`.
pub fn decode_allowance_result(hex: &str) -> Result<EvmU256, EvmError> {
    let bytes = decode_hex_data(hex).map_err(|_| EvmError::InvalidAllowance)?;
    let word: [u8; 32] = bytes.try_into().map_err(|_| EvmError::InvalidAllowance)?;
    Ok(EvmU256::from_be_bytes(word))
}

/// Classify an observed allowance against the exact amount required for this
/// step. Sufficient allowance skips approval; otherwise only the required
/// amount for the designated CCTP spender is proposed.
pub fn classify_allowance(
    profile: &EvmProfile,
    owner: EvmAddress,
    spender: EvmAddress,
    required: UsdcAmount,
    current: EvmU256,
) -> Result<AllowanceDecision, EvmError> {
    profile.verify_spender(&spender)?;
    if required.base_units() == 0 || required.base_units() > MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(EvmError::InvalidAllowance);
    }
    let observation = AllowanceObservation::new(profile, owner, spender.clone(), current)?;
    let required_word = EvmU256::from_u64(required.base_units());
    if current >= required_word {
        Ok(AllowanceDecision::Sufficient {
            observation,
            required: required_word,
        })
    } else {
        let call = build_approve_call(profile, &spender, required)?;
        Ok(AllowanceDecision::ApproveRequired {
            observation,
            required: required_word,
            call,
        })
    }
}

/// R11 residual allowance report. The plugin only reports the remaining
/// allowance, its risk and manual guidance; it never revokes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResidualAllowance {
    chain: BridgeChain,
    token: EvmAddress,
    spender: EvmAddress,
    allowance: EvmU256,
    residual: bool,
    auto_revoke: bool,
    guidance: &'static str,
}

const RESIDUAL_GUIDANCE: &str = "Residual allowance remains for the designated CCTP spender; it is not automatically revoked. Revoke manually only if you no longer intend to burn.";
const CLEAR_GUIDANCE: &str = "No residual allowance remains for the designated CCTP spender.";

impl ResidualAllowance {
    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn token(&self) -> &EvmAddress {
        &self.token
    }

    pub fn spender(&self) -> &EvmAddress {
        &self.spender
    }

    pub fn allowance(&self) -> EvmU256 {
        self.allowance
    }

    pub fn has_residual(&self) -> bool {
        self.residual
    }

    pub fn auto_revoke(&self) -> bool {
        self.auto_revoke
    }

    pub fn guidance(&self) -> &'static str {
        self.guidance
    }
}

/// Build the R11 report for an observed residual allowance. Even a large or
/// infinite existing allowance is only reported, never revoked or increased.
pub fn report_residual_allowance(
    profile: &EvmProfile,
    spender: &EvmAddress,
    current: EvmU256,
) -> Result<ResidualAllowance, EvmError> {
    profile.verify_spender(spender)?;
    let residual = !current.is_zero();
    Ok(ResidualAllowance {
        chain: profile.chain(),
        token: profile.native_usdc(),
        spender: spender.clone(),
        allowance: current,
        residual,
        auto_revoke: false,
        guidance: if residual {
            RESIDUAL_GUIDANCE
        } else {
            CLEAR_GUIDANCE
        },
    })
}
