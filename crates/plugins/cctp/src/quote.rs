//! CCTP V2 protocol fee terms arithmetic: protocol fee from the injected
//! fee-rate fact and post-submit requested-versus-actual mode reporting.
//! Standard/Fast mode choice, Fast allowance capacity, quote bounds,
//! maximum-debit/minimum-received and unknown-cost outcomes live in the
//! bridge-transfer QuoteTransfer operation.

use uniclaviger_data::bridge::{
    BridgeMode, Fact, UnknownReason, UnknownReasonCode, UsdcAmount, UsdcFee,
};

use crate::constants;
use crate::task::{
    CctpErrorCode, CctpFeeBps, CctpModeInput, CctpModeOutcome, CctpModeResult, CctpQuoteInput,
};

/// Build the post-submit mode result, rejecting unknown thresholds and
/// non-positive net amounts while always reporting both requested and actual
/// modes without permitting a re-burn or extra fee.
pub(crate) fn build_mode_result(
    requested_mode: BridgeMode,
    requested_threshold: u32,
    actual_threshold: u32,
    amount: UsdcAmount,
    fee_executed: UsdcFee,
    protocol_fee: UsdcFee,
) -> Result<CctpModeResult, CctpErrorCode> {
    if requested_threshold != constants::finality_threshold(requested_mode) {
        return Err(CctpErrorCode::InvalidInput);
    }
    let actual_mode =
        constants::mode_for_threshold(actual_threshold).ok_or(CctpErrorCode::InvalidInput)?;
    if actual_threshold < requested_threshold {
        return Err(CctpErrorCode::InvalidInput);
    }
    if fee_executed.base_units() >= amount.base_units() {
        return Err(CctpErrorCode::NetNotPositive);
    }
    let min_received_units = amount.base_units() - fee_executed.base_units();
    let min_received =
        UsdcAmount::new(min_received_units).map_err(|_| CctpErrorCode::NetNotPositive)?;
    let mode_mismatch = requested_mode != actual_mode;
    let mismatch_code = if requested_mode == BridgeMode::Fast && actual_mode == BridgeMode::Standard
    {
        Some(CctpErrorCode::RequestedFastActualStandard)
    } else {
        None
    };
    Ok(CctpModeResult {
        requested_mode,
        actual_mode,
        requested_finality_threshold: requested_threshold,
        actual_finality_threshold_executed: actual_threshold,
        amount,
        fee_executed,
        protocol_fee,
        min_received,
        mode_mismatch,
        mismatch_code,
        re_burn_allowed: false,
        extra_fee_charged: fee_executed.base_units() > protocol_fee.base_units(),
        must_report_both_modes: mode_mismatch,
    })
}

pub(crate) fn compute_mode_result(input: &CctpModeInput) -> CctpModeOutcome {
    match build_mode_result(
        input.requested_mode,
        input.requested_finality_threshold,
        input.actual_finality_threshold_executed,
        input.amount,
        input.fee_executed,
        input.protocol_fee,
    ) {
        Ok(result) => CctpModeOutcome {
            mode_result: Some(result),
            error_code: None,
        },
        Err(code) => CctpModeOutcome {
            mode_result: None,
            error_code: Some(code),
        },
    }
}

/// Internal protocol terms class used to drive the closed quote flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuoteTermsClass {
    Terms,
    FeeUnknown,
    InvalidFee,
}

/// Internal protocol terms draft before the task drives its flow.
pub(crate) struct QuoteDraft {
    pub(crate) result_class: QuoteTermsClass,
    pub(crate) protocol_fee: Fact<UsdcFee>,
    pub(crate) fee_bps: Option<CctpFeeBps>,
    pub(crate) protocol_fee_base_units: Option<u64>,
}

fn unknown_reason(code: UnknownReasonCode, message: &str) -> UnknownReason {
    UnknownReason::new(code, message).expect("static unknown reason text is valid")
}

/// Compute one protocol fee term fact from the injected fee-rate fact and
/// checked transfer amount. Unknown fee rates are carried as `Fact::Unknown`
/// with the original reason and never replaced by zero.
pub(crate) fn compute_quote(input: &CctpQuoteInput) -> QuoteDraft {
    let bps = match &input.fee_bps {
        Fact::Known(bps) => bps.clone(),
        Fact::Unknown(reason) => {
            return QuoteDraft {
                result_class: QuoteTermsClass::FeeUnknown,
                protocol_fee: Fact::Unknown(reason.clone()),
                fee_bps: None,
                protocol_fee_base_units: None,
            };
        }
    };
    let fee_units = match bps.fee_for_units(input.amount.base_units()) {
        Ok(units) => units,
        Err(_) => {
            return QuoteDraft {
                result_class: QuoteTermsClass::InvalidFee,
                protocol_fee: Fact::Known(UsdcFee::ZERO),
                fee_bps: Some(bps),
                protocol_fee_base_units: None,
            };
        }
    };
    let fee = match UsdcFee::new(fee_units) {
        Ok(fee) => fee,
        Err(_) => {
            return QuoteDraft {
                result_class: QuoteTermsClass::InvalidFee,
                protocol_fee: Fact::Unknown(unknown_reason(
                    UnknownReasonCode::InsufficientData,
                    "protocol fee is out of range",
                )),
                fee_bps: Some(bps),
                protocol_fee_base_units: None,
            };
        }
    };
    QuoteDraft {
        result_class: QuoteTermsClass::Terms,
        protocol_fee: Fact::Known(fee),
        fee_bps: Some(bps),
        protocol_fee_base_units: Some(fee_units),
    }
}
