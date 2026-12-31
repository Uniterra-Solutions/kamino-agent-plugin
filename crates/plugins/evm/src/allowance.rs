//! Native USDC allowance observation, exact-amount approval decisions and R11
//! residual allowance reporting.
//!
//! The closed DecideApproval operation validates the EVM source chain and the
//! profile's designated CCTP spender, then answers Skip when the observed
//! allowance already covers this step or ExactAmount with the single exact
//! approval call. Unsupported sources and wrong spenders are named failures.
//! Infinite or larger approvals are unrepresentable, and a residual allowance
//! is only reported with manual guidance; the plugin never revokes it.

use uniclaviger_data::bridge::{BridgeChain, EvmAddress, UsdcAmount};
use uniclaviger_kernel::machine;

use crate::calldata::{EvmCall, EvmU256, build_approve_call};
use crate::encode::decode_hex_data;
use crate::{EvmError, EvmProfile};

machine! {
    /// DecideApproval operation: validate the EVM source and designated CCTP
    /// spender, then compare the observed allowance with the exact amount
    /// required for this step. Sufficient allowance answers Skip; a shortfall
    /// answers ExactAmount with the one exact approval call. Every other cell
    /// is an explicit reject returning `None` with no self-loop.
    pub decide_approval_flow {
        initial: Requested;
        states { Requested, CheckingSource, CheckingSpender, Deciding, Finalizing }
        terminal { Skip, ExactAmount, UnsupportedSource, WrongSpender }
        events {
            Begin, SourceAccepted, SourceUnsupported, SpenderAccepted,
            SpenderRejected, AllowanceSufficient, AllowanceInsufficient,
            ReachSkip, ReachExactAmount, ReachUnsupportedSource, ReachWrongSpender
        }
        open {}
        transitions {
            Requested {
                Begin => CheckingSource,
            }
            CheckingSource {
                SourceAccepted => CheckingSpender,
                SourceUnsupported => Finalizing,
            }
            CheckingSpender {
                SpenderAccepted => Deciding,
                SpenderRejected => Finalizing,
            }
            Deciding {
                AllowanceSufficient => Finalizing,
                AllowanceInsufficient => Finalizing,
            }
            Finalizing {
                ReachSkip => Skip,
                ReachExactAmount => ExactAmount,
                ReachUnsupportedSource => UnsupportedSource,
                ReachWrongSpender => WrongSpender,
            }
        }
        reject {
            Requested {
                SourceAccepted, SourceUnsupported, SpenderAccepted,
                SpenderRejected, AllowanceSufficient, AllowanceInsufficient,
                ReachSkip, ReachExactAmount, ReachUnsupportedSource,
                ReachWrongSpender
            }
            CheckingSource {
                Begin, SpenderAccepted, SpenderRejected, AllowanceSufficient,
                AllowanceInsufficient, ReachSkip, ReachExactAmount,
                ReachUnsupportedSource, ReachWrongSpender
            }
            CheckingSpender {
                Begin, SourceAccepted, SourceUnsupported, AllowanceSufficient,
                AllowanceInsufficient, ReachSkip, ReachExactAmount,
                ReachUnsupportedSource, ReachWrongSpender
            }
            Deciding {
                Begin, SourceAccepted, SourceUnsupported, SpenderAccepted,
                SpenderRejected, ReachSkip, ReachExactAmount,
                ReachUnsupportedSource, ReachWrongSpender
            }
            Finalizing {
                Begin, SourceAccepted, SourceUnsupported, SpenderAccepted,
                SpenderRejected, AllowanceSufficient, AllowanceInsufficient
            }
        }
    }
}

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

    fn observed(
        profile: &EvmProfile,
        owner: EvmAddress,
        spender: EvmAddress,
        allowance: EvmU256,
    ) -> Self {
        Self {
            chain: profile.chain(),
            owner,
            spender,
            token: profile.native_usdc(),
            allowance,
        }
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

/// Declared input for the DecideApproval operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecideApprovalInput {
    pub source: BridgeChain,
    pub owner: EvmAddress,
    pub spender: EvmAddress,
    pub required: UsdcAmount,
    pub current: EvmU256,
}

/// Complete DecideApproval answer: Skip for a sufficient observed allowance,
/// ExactAmount with the single exact-amount approval call for a shortfall, or
/// a named UnsupportedSource/WrongSpender refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideApprovalOutcome {
    Skip {
        observation: AllowanceObservation,
        required: EvmU256,
    },
    ExactAmount {
        observation: AllowanceObservation,
        spender: EvmAddress,
        amount: UsdcAmount,
        required: EvmU256,
        call: EvmCall,
    },
    UnsupportedSource,
    WrongSpender,
}

impl DecideApprovalOutcome {
    pub fn terminal_state(&self) -> decide_approval_flow::State {
        match self {
            Self::Skip { .. } => decide_approval_flow::State::Skip,
            Self::ExactAmount { .. } => decide_approval_flow::State::ExactAmount,
            Self::UnsupportedSource => decide_approval_flow::State::UnsupportedSource,
            Self::WrongSpender => decide_approval_flow::State::WrongSpender,
        }
    }

    pub fn approval_required(&self) -> bool {
        matches!(self, Self::ExactAmount { .. })
    }

    pub fn observation(&self) -> &AllowanceObservation {
        match self {
            Self::Skip { observation, .. } | Self::ExactAmount { observation, .. } => observation,
            Self::UnsupportedSource | Self::WrongSpender => {
                panic!("DecideApproval refused the source or spender before observing allowance")
            }
        }
    }

    pub fn required(&self) -> EvmU256 {
        match self {
            Self::Skip { required, .. } | Self::ExactAmount { required, .. } => *required,
            Self::UnsupportedSource | Self::WrongSpender => {
                panic!("DecideApproval refused the source or spender before deciding amount")
            }
        }
    }

    pub fn approve_call(&self) -> Option<&EvmCall> {
        match self {
            Self::Skip { .. } | Self::UnsupportedSource | Self::WrongSpender => None,
            Self::ExactAmount { call, .. } => Some(call),
        }
    }
}

/// The single public DecideApproval operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecideApprovalTask;

impl DecideApprovalTask {
    pub fn new() -> Self {
        Self
    }

    /// Decide whether the observed allowance covers the exact required amount
    /// for the designated CCTP spender on the selected EVM source.
    pub fn run(&self, input: DecideApprovalInput) -> DecideApprovalOutcome {
        let mut state = decide_approval_flow::State::Requested
            .step(decide_approval_flow::Event::Begin)
            .expect("decide_approval_flow accepts Begin from Requested");
        debug_assert_eq!(state, decide_approval_flow::State::CheckingSource);
        let profile = match EvmProfile::select(input.source) {
            Ok(profile) => {
                state = state
                    .step(decide_approval_flow::Event::SourceAccepted)
                    .expect("decide_approval_flow accepts an EVM source");
                profile
            }
            Err(_) => {
                let finalizing = state
                    .step(decide_approval_flow::Event::SourceUnsupported)
                    .expect("decide_approval_flow declares unsupported source");
                let terminal = finalizing
                    .step(decide_approval_flow::Event::ReachUnsupportedSource)
                    .expect("decide_approval_flow reaches UnsupportedSource");
                debug_assert_eq!(terminal, decide_approval_flow::State::UnsupportedSource);
                return DecideApprovalOutcome::UnsupportedSource;
            }
        };
        if profile.verify_spender(&input.spender).is_err() {
            let finalizing = state
                .step(decide_approval_flow::Event::SpenderRejected)
                .expect("decide_approval_flow declares wrong spender");
            let terminal = finalizing
                .step(decide_approval_flow::Event::ReachWrongSpender)
                .expect("decide_approval_flow reaches WrongSpender");
            debug_assert_eq!(terminal, decide_approval_flow::State::WrongSpender);
            return DecideApprovalOutcome::WrongSpender;
        }
        state = state
            .step(decide_approval_flow::Event::SpenderAccepted)
            .expect("decide_approval_flow accepts the designated spender");
        let observation = AllowanceObservation::observed(
            profile,
            input.owner,
            input.spender.clone(),
            input.current,
        );
        let required = EvmU256::from_u64(input.required.base_units());
        if input.current >= required {
            let finalizing = state
                .step(decide_approval_flow::Event::AllowanceSufficient)
                .expect("decide_approval_flow declares sufficient allowance");
            let terminal = finalizing
                .step(decide_approval_flow::Event::ReachSkip)
                .expect("decide_approval_flow reaches Skip");
            debug_assert_eq!(terminal, decide_approval_flow::State::Skip);
            DecideApprovalOutcome::Skip {
                observation,
                required,
            }
        } else {
            let call = build_approve_call(profile, &input.spender, input.required)
                .expect("checked spender and bounded amount build an exact approval call");
            let finalizing = state
                .step(decide_approval_flow::Event::AllowanceInsufficient)
                .expect("decide_approval_flow declares insufficient allowance");
            let terminal = finalizing
                .step(decide_approval_flow::Event::ReachExactAmount)
                .expect("decide_approval_flow reaches ExactAmount");
            debug_assert_eq!(terminal, decide_approval_flow::State::ExactAmount);
            DecideApprovalOutcome::ExactAmount {
                observation,
                spender: input.spender,
                amount: input.required,
                required,
                call,
            }
        }
    }
}

/// Decode one 32-byte `eth_call` result word for `allowance`.
pub(crate) fn decode_allowance_result(hex: &str) -> Result<EvmU256, EvmError> {
    let bytes = decode_hex_data(hex).map_err(|_| EvmError::InvalidAllowance)?;
    let word: [u8; 32] = bytes.try_into().map_err(|_| EvmError::InvalidAllowance)?;
    Ok(EvmU256::from_be_bytes(word))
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
