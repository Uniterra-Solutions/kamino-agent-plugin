//! Standard/Fast CCTP protocol quote arithmetic: protocol fee, fee rate,
//! Fast allowance gating and post-submit requested-versus-actual mode
//! reporting. Amount/fee-bound, maximum-debit and minimum-received policy live
//! in the bridge-transfer CheckProtocolAmount operation.

use uniclaviger_data::bridge::{
    BridgeFieldReason, BridgeMode, BridgeRoute, Fact, UnknownReason, UnknownReasonCode,
    UsdcAmount, UsdcFee,
};

use crate::constants;
use crate::task::{
    CctpErrorCode, CctpFeeBps, CctpModeInput, CctpModeOutcome, CctpModeResult, CctpQuoteInput,
    CctpQuoteOutcomeFields, CctpQuoteResultClass,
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

fn unknown_reason(code: UnknownReasonCode, message: &str) -> UnknownReason {
    UnknownReason::new(code, message).expect("static unknown reason text is valid")
}

fn missing_reason(field: &str, reason: &str) -> BridgeFieldReason {
    BridgeFieldReason::new(field, reason).expect("static missing reason text is valid")
}

/// Draft quote outcome before the public task wrapper classifies its terminal.
pub(crate) struct QuoteDraft {
    pub(crate) result_class: CctpQuoteResultClass,
    pub(crate) route: BridgeRoute,
    pub(crate) amount: UsdcAmount,
    pub(crate) mode: BridgeMode,
    pub(crate) protocol_fee: Fact<UsdcFee>,
    pub(crate) fee_bps: Option<CctpFeeBps>,
    pub(crate) protocol_fee_base_units: Option<u64>,
    pub(crate) quoted_at: uniclaviger_data::shapes::Timestamp,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) missing_reasons: Vec<BridgeFieldReason>,
    pub(crate) alternatives: Vec<String>,
    pub(crate) re_quote_allowed: bool,
    pub(crate) mode_result: Option<CctpModeResult>,
}

impl QuoteDraft {
    fn base(input: &CctpQuoteInput, protocol_fee: Fact<UsdcFee>) -> Self {
        let fee_bps = if input.mode == BridgeMode::Standard {
            CctpFeeBps::parse("0").ok()
        } else {
            match &input.fee_bps {
                Fact::Known(bps) => Some(bps.clone()),
                Fact::Unknown(_) => None,
            }
        };
        Self {
            result_class: CctpQuoteResultClass::Refused,
            route: input.route,
            amount: input.amount,
            mode: input.mode,
            protocol_fee,
            fee_bps,
            protocol_fee_base_units: None,
            quoted_at: input.quoted_at,
            error_code: None,
            missing_reasons: Vec::new(),
            alternatives: Vec::new(),
            re_quote_allowed: false,
            mode_result: None,
        }
    }
}

/// Compute one Standard/Fast protocol quote from injected fee and allowance
/// facts. Unknown fees are carried as `Fact::Unknown` and never replaced by
/// zero. Amount/fee-bound policy is answered by bridge-transfer
/// CheckProtocolAmount.
pub(crate) fn compute_quote(input: &CctpQuoteInput) -> QuoteDraft {
    if input.mode == BridgeMode::Standard {
        let fee = UsdcFee::ZERO;
        let mut draft = QuoteDraft::base(input, Fact::Known(fee));
        draft.protocol_fee_base_units = Some(0);
        draft.result_class = CctpQuoteResultClass::Quoted;
        return draft;
    }

    let fee_fact = match &input.fee_bps {
        Fact::Known(_) => Fact::Known(UsdcFee::ZERO),
        Fact::Unknown(reason) => Fact::Unknown(reason.clone()),
    };
    let mut draft = QuoteDraft::base(input, fee_fact);
    let bps = match &input.fee_bps {
        Fact::Known(bps) => bps.clone(),
        Fact::Unknown(reason) => {
            draft.protocol_fee = Fact::Unknown(reason.clone());
            draft.missing_reasons.push(missing_reason(
                "protocolFeeBaseUnits",
                "protocol fee unknown; Iris fee endpoint unavailable",
            ));
            draft.missing_reasons.push(missing_reason(
                "minReceivedBaseUnits",
                "cannot compute minimum received without protocol fee",
            ));
            draft.error_code = Some(CctpErrorCode::ProtocolFeeUnknown);
            draft.result_class = CctpQuoteResultClass::FeeUnknown;
            return draft;
        }
    };
    let fee_units = match bps.fee_for_units(input.amount.base_units()) {
        Ok(units) => units,
        Err(_) => {
            draft.error_code = Some(CctpErrorCode::InvalidFee);
            draft.result_class = CctpQuoteResultClass::Refused;
            return draft;
        }
    };
    let fee = match UsdcFee::new(fee_units) {
        Ok(fee) => fee,
        Err(_) => {
            draft.protocol_fee = Fact::Unknown(unknown_reason(
                UnknownReasonCode::InsufficientData,
                "protocol fee is out of range",
            ));
            draft.error_code = Some(CctpErrorCode::InvalidFee);
            draft.result_class = CctpQuoteResultClass::Refused;
            return draft;
        }
    };
    draft.protocol_fee = Fact::Known(fee);
    draft.protocol_fee_base_units = Some(fee_units);

    match &input.fast_allowance {
        Fact::Known(allowance) => {
            if allowance.base_units() < input.amount.base_units() {
                draft.missing_reasons.push(missing_reason(
                    "fastAllowance",
                    "Fast Transfer allowance is below requested amount",
                ));
                draft.alternatives = vec![
                    "wait_for_replenishment".to_string(),
                    "use_standard".to_string(),
                ];
                draft.re_quote_allowed = true;
                draft.error_code = Some(CctpErrorCode::FastAllowanceInsufficient);
                draft.result_class = CctpQuoteResultClass::FastAllowanceInsufficient;
                return draft;
            }
            draft.result_class = CctpQuoteResultClass::Quoted;
            draft
        }
        Fact::Unknown(reason) => {
            draft.protocol_fee = Fact::Known(fee);
            draft.missing_reasons.push(missing_reason(
                "fastAllowance",
                "Fast Transfer allowance is unknown",
            ));
            draft.re_quote_allowed = true;
            draft.error_code = Some(CctpErrorCode::QuoteUnavailable);
            draft.result_class = CctpQuoteResultClass::ReQuoteRequired;
            let _ = reason;
            draft
        }
    }
}

/// Convert a draft into public outcome fields.
pub(crate) fn draft_to_fields(draft: QuoteDraft) -> CctpQuoteOutcomeFields {
    CctpQuoteOutcomeFields {
        result_class: draft.result_class,
        route: draft.route,
        amount: draft.amount,
        mode: draft.mode,
        requested_mode: draft.mode,
        protocol_fee: draft.protocol_fee,
        fee_bps: draft.fee_bps,
        protocol_fee_base_units: draft.protocol_fee_base_units,
        quoted_at: draft.quoted_at,
        error_code: draft.error_code,
        missing_reasons: draft.missing_reasons,
        alternatives: draft.alternatives,
        re_quote_allowed: draft.re_quote_allowed,
        mode_result: draft.mode_result,
    }
}
