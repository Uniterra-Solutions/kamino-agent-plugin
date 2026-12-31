//! Write intent validation, quote compatibility, preview warnings and the
//! authorization/confirmation task machine.
//!
//! Every function here is pure and reads only shared data shapes.

use uniclaviger_data::shapes::Network;
use uniclaviger_data::write::*;

uniclaviger_kernel::machine! {
    /// Independent historical authorization/confirmation input machine. This
    /// is a non-executable transition table kept for historical validation
    /// assertions only; the public v1 confirmation task and its TTY path were
    /// deleted. Non-stage events keep the original historical step result.
    pub(crate) historical_write_intent_flow {
        initial: Draft;
        states { Draft, Previewed, Confirmed }
        terminal { Refused, Failed, Cancelled, NeedsPreview }
        events {
            IntentValid, Rejected, TargetReadFailed, Confirmed, Declined, Expired,
            DigestMismatch, TargetMismatch, StateChanged, BoundsExceeded,
            PlanChangedWithinBounds, PlanChangedOutsideBounds
        }
        open {}
        transitions {
            Draft {
                IntentValid => Previewed,
                Rejected => Refused,
                TargetReadFailed => Failed,
                Confirmed => Draft,
                Declined => Draft,
                Expired => Draft,
                DigestMismatch => Draft,
                TargetMismatch => Draft,
                StateChanged => Draft,
                BoundsExceeded => Draft,
                PlanChangedWithinBounds => Draft,
                PlanChangedOutsideBounds => Draft,
            }
            Previewed {
                IntentValid => Previewed,
                Rejected => Refused,
                TargetReadFailed => Failed,
                Confirmed => Confirmed,
                Declined => Cancelled,
                Expired => NeedsPreview,
                DigestMismatch => NeedsPreview,
                TargetMismatch => NeedsPreview,
                StateChanged => NeedsPreview,
                BoundsExceeded => NeedsPreview,
                PlanChangedWithinBounds => Previewed,
                PlanChangedOutsideBounds => NeedsPreview,
            }
            Confirmed {
                IntentValid => Confirmed,
                Rejected => Confirmed,
                TargetReadFailed => Confirmed,
                Confirmed => Confirmed,
                Declined => Confirmed,
                Expired => Confirmed,
                DigestMismatch => Confirmed,
                TargetMismatch => Confirmed,
                StateChanged => Confirmed,
                BoundsExceeded => Confirmed,
                PlanChangedWithinBounds => Confirmed,
                PlanChangedOutsideBounds => NeedsPreview,
            }
        }
    }
}

/// Validate the frozen intent before reading chain state, planning or signing.
pub(crate) fn validate_intent(intent: &WriteIntent) -> Result<(), WriteErrorCode> {
    if intent.network() != Network::MainnetBeta {
        return Err(WriteErrorCode::UnsupportedNetwork);
    }
    match (intent.operation(), intent.amount()) {
        (WriteOperation::DepositCollateral, AmountSpec::LiquidityBaseUnits(value)) => {
            if value == 0 {
                return Err(WriteErrorCode::InvalidAmount);
            }
        }
        (WriteOperation::WithdrawCollateral, AmountSpec::CollateralBaseUnits(value)) => {
            if value == 0 {
                return Err(WriteErrorCode::InvalidAmount);
            }
        }
        (WriteOperation::WithdrawCollateral, AmountSpec::AllCollateral) => {}
        (WriteOperation::DepositCollateral, AmountSpec::CollateralBaseUnits(_))
        | (WriteOperation::DepositCollateral, AmountSpec::AllCollateral)
        | (WriteOperation::WithdrawCollateral, AmountSpec::LiquidityBaseUnits(_)) => {
            return Err(WriteErrorCode::InvalidAmount);
        }
    }
    match (intent.operation(), intent.obligation_resolution()) {
        (WriteOperation::WithdrawCollateral, ObligationResolution::CreateNew { .. }) => {
            return Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw);
        }
        (
            _,
            ObligationResolution::CreateNew {
                tag,
                id,
                create_user_metadata: _,
                pda: _,
            },
        ) => {
            if *tag != 0 || *id != 0 {
                return Err(WriteErrorCode::ObligationInitUnsupported);
            }
        }
        (_, ObligationResolution::UseExisting { .. }) => {}
    }
    Ok(())
}

/// Verify that the supplied quote matches the intent operation and amount.
pub(crate) fn validate_quote(
    intent: &WriteIntent,
    quote: &CollateralQuote,
) -> Result<(), WriteErrorCode> {
    match (intent.operation(), intent.amount(), quote) {
        (
            WriteOperation::DepositCollateral,
            AmountSpec::LiquidityBaseUnits(amount),
            CollateralQuote::Deposit {
                requested_liquidity,
                ..
            },
        ) => {
            if amount != *requested_liquidity {
                return Err(WriteErrorCode::InvalidAmount);
            }
        }
        (
            WriteOperation::WithdrawCollateral,
            AmountSpec::CollateralBaseUnits(amount),
            CollateralQuote::Withdraw { collateral, .. },
        ) => {
            if amount != *collateral {
                return Err(WriteErrorCode::InvalidAmount);
            }
        }
        (
            WriteOperation::WithdrawCollateral,
            AmountSpec::AllCollateral,
            CollateralQuote::Withdraw { collateral, .. },
        ) => {
            if *collateral == 0 {
                return Err(WriteErrorCode::InvalidAmount);
            }
        }
        _ => return Err(WriteErrorCode::InvalidAmount),
    }
    Ok(())
}

/// Instruction summary displayed in the preview.
pub(crate) fn instruction_summary(intent: &WriteIntent) -> Vec<InstructionKind> {
    let mut instructions = vec![InstructionKind::ComputeBudget];
    match (intent.operation(), intent.obligation_resolution()) {
        (
            WriteOperation::DepositCollateral,
            ObligationResolution::CreateNew {
                create_user_metadata: true,
                ..
            },
        ) => {
            instructions.push(InstructionKind::InitUserMetadata);
            instructions.push(InstructionKind::InitObligation);
        }
        (WriteOperation::DepositCollateral, ObligationResolution::CreateNew { .. }) => {
            instructions.push(InstructionKind::InitObligation);
        }
        _ => {}
    }
    instructions.push(InstructionKind::RefreshReserve);
    instructions.push(InstructionKind::RefreshObligation);
    match intent.operation() {
        WriteOperation::DepositCollateral => {
            instructions.push(InstructionKind::DepositCollateralV2)
        }
        WriteOperation::WithdrawCollateral => {
            instructions.push(InstructionKind::WithdrawCollateralV2)
        }
    }
    instructions
}

/// Preview warnings. Creating an obligation and closing an obligation are
/// always explicit; the transaction itself is always irreversible.
pub(crate) fn preview_warnings(intent: &WriteIntent, quote: &CollateralQuote) -> Vec<String> {
    let mut warnings = vec!["IrreversibleTransaction".to_string()];
    if matches!(
        intent.obligation_resolution(),
        ObligationResolution::CreateNew { .. }
    ) {
        warnings.push("ObligationWillBeCreated".to_string());
    }
    if matches!(
        quote,
        CollateralQuote::Withdraw {
            closes_obligation: true,
            ..
        }
    ) {
        warnings.push("ObligationWillClose".to_string());
    }
    warnings
}
