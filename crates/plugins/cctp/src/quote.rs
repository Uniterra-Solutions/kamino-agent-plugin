//! Standard/Fast CCTP quote arithmetic: transfer amount, estimated protocol
//! fee, fee bound, maximum debitable USDC, minimum received, Fast allowance
//! gating and post-submit requested-versus-actual mode reporting.

use uniclaviger_data::bridge::{
    BridgeFieldReason, BridgeMode, BridgeRoute, Fact, MAX_BRIDGE_USDC_BASE_UNITS, UnknownReason,
    UnknownReasonCode, UsdcAmount, UsdcFee,
};

use crate::constants;
use crate::task::{
    CctpAmountOutcome, CctpErrorCode, CctpFeeBps, CctpModeInput, CctpModeOutcome, CctpModeResult,
    CctpQuoteInput, CctpQuoteOutcomeFields, CctpQuoteResultClass,
};

/// Amount precheck result for a textual USDC input.
pub(crate) struct AmountCheck {
    pub(crate) amount: Option<UsdcAmount>,
    pub(crate) base_units: Option<u64>,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) missing_reason: Option<String>,
}

impl AmountCheck {
    fn into_outcome(self) -> CctpAmountOutcome {
        CctpAmountOutcome {
            amount: self.amount,
            base_units: self.base_units,
            error_code: self.error_code,
            missing_reason: self.missing_reason,
        }
    }
}

/// Accepted amount computation shared with the quote draft.
pub(crate) fn check_amount(text: &str) -> AmountCheck {
    if text.is_empty() {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::InvalidAmount),
            missing_reason: Some("amount must be canonical positive decimal".to_string()),
        };
    }
    if text.starts_with('-') {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::AmountNegative),
            missing_reason: Some("amount must be canonical positive decimal".to_string()),
        };
    }
    if text.starts_with('+') || text.chars().any(char::is_whitespace) {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::InvalidAmount),
            missing_reason: Some("amount must be canonical positive decimal".to_string()),
        };
    }
    let mut parts = text.split('.');
    let integer = parts.next().unwrap_or("");
    let fraction = parts.next();
    if parts.next().is_some()
        || integer.is_empty()
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || (integer.len() > 1 && integer.starts_with('0'))
    {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::InvalidAmount),
            missing_reason: Some("amount must be canonical positive decimal".to_string()),
        };
    }
    let fraction_text = match fraction {
        None => "",
        Some(value) => {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return AmountCheck {
                    amount: None,
                    base_units: None,
                    error_code: Some(CctpErrorCode::InvalidAmount),
                    missing_reason: Some("amount must be canonical positive decimal".to_string()),
                };
            }
            if value.len() > 6 {
                return AmountCheck {
                    amount: None,
                    base_units: None,
                    error_code: Some(CctpErrorCode::AmountOverPrecision),
                    missing_reason: Some("more than 6 decimal places".to_string()),
                };
            }
            value
        }
    };
    let whole: u128 = match integer.parse() {
        Ok(value) => value,
        Err(_) => {
            return AmountCheck {
                amount: None,
                base_units: None,
                error_code: Some(CctpErrorCode::AmountAboveLimit),
                missing_reason: Some("exceeds 10,000,000 USDC per-transfer limit".to_string()),
            };
        }
    };
    let mut fraction_units: u128 = 0;
    for byte in fraction_text.bytes() {
        fraction_units = fraction_units * 10 + u128::from(byte - b'0');
    }
    for _ in fraction_text.len()..6 {
        fraction_units *= 10;
    }
    let Some(units) = whole
        .checked_mul(1_000_000)
        .and_then(|value| value.checked_add(fraction_units))
    else {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::AmountAboveLimit),
            missing_reason: Some("exceeds 10,000,000 USDC per-transfer limit".to_string()),
        };
    };
    if units == 0 {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::AmountZero),
            missing_reason: Some("amount must be greater than zero".to_string()),
        };
    }
    if units > u128::from(MAX_BRIDGE_USDC_BASE_UNITS) {
        return AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::AmountAboveLimit),
            missing_reason: Some("exceeds 10,000,000 USDC per-transfer limit".to_string()),
        };
    }
    let units = units as u64;
    match UsdcAmount::new(units) {
        Ok(amount) => AmountCheck {
            amount: Some(amount),
            base_units: Some(units),
            error_code: None,
            missing_reason: None,
        },
        Err(_) => AmountCheck {
            amount: None,
            base_units: None,
            error_code: Some(CctpErrorCode::AmountAboveLimit),
            missing_reason: Some("exceeds 10,000,000 USDC per-transfer limit".to_string()),
        },
    }
}

pub(crate) fn check_amount_outcome(text: &str) -> CctpAmountOutcome {
    check_amount(text).into_outcome()
}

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
    pub(crate) fee_bound: Option<UsdcFee>,
    pub(crate) protocol_fee_base_units: Option<u64>,
    pub(crate) fee_bound_base_units: Option<u64>,
    pub(crate) max_debit_base_units: Option<u64>,
    pub(crate) min_received_base_units: Option<u64>,
    pub(crate) net_received_base_units: Option<u64>,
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
            fee_bound: None,
            protocol_fee_base_units: None,
            fee_bound_base_units: None,
            max_debit_base_units: None,
            min_received_base_units: None,
            net_received_base_units: None,
            quoted_at: input.quoted_at,
            error_code: None,
            missing_reasons: Vec::new(),
            alternatives: Vec::new(),
            re_quote_allowed: false,
            mode_result: None,
        }
    }
}

/// Compute one Standard/Fast quote from injected fee and allowance facts.
/// Unknown fees are carried as `Fact::Unknown` and never replaced by zero.
pub(crate) fn compute_quote(input: &CctpQuoteInput) -> QuoteDraft {
    if input.mode == BridgeMode::Standard {
        let fee = UsdcFee::ZERO;
        let mut draft = QuoteDraft::base(input, Fact::Known(fee));
        draft.protocol_fee_base_units = Some(0);
        let fee_bound = input.fee_cap.unwrap_or(fee);
        if fee_bound.base_units() >= input.amount.base_units() {
            draft.missing_reasons.push(missing_reason(
                "feeBound",
                "fee bound must be less than the transfer amount",
            ));
            draft.error_code = Some(CctpErrorCode::InvalidFee);
            draft.result_class = CctpQuoteResultClass::Refused;
            return draft;
        }
        let max_debit = input.amount.base_units() + fee_bound.base_units();
        let min_received = input.amount.base_units() - fee_bound.base_units();
        draft.fee_bound = Some(fee_bound);
        draft.fee_bound_base_units = Some(fee_bound.base_units());
        draft.max_debit_base_units = Some(max_debit);
        draft.min_received_base_units = Some(min_received);
        draft.net_received_base_units = Some(input.amount.base_units());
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
    if fee_units >= input.amount.base_units() {
        draft.min_received_base_units = Some(0);
        draft.net_received_base_units = Some(0);
        let bound = input.fee_cap.unwrap_or(fee);
        draft.fee_bound = Some(bound);
        draft.fee_bound_base_units = Some(bound.base_units());
        draft.max_debit_base_units = Some(input.amount.base_units() + bound.base_units());
        draft.missing_reasons.push(missing_reason(
            "netReceivedBaseUnits",
            "net received must be greater than zero",
        ));
        draft.error_code = Some(CctpErrorCode::NetNotPositive);
        draft.result_class = CctpQuoteResultClass::Refused;
        return draft;
    }
    let net_received = input.amount.base_units() - fee_units;
    let fee_bound = match input.fee_cap {
        Some(cap) => {
            if cap.base_units() < fee_units {
                draft.fee_bound = Some(cap);
                draft.fee_bound_base_units = Some(cap.base_units());
                draft.max_debit_base_units = Some(input.amount.base_units() + cap.base_units());
                draft.min_received_base_units = Some(net_received);
                draft.net_received_base_units = Some(net_received);
                draft.missing_reasons.push(missing_reason(
                    "maxFeeBaseUnits",
                    "fee bound is below quoted protocol fee",
                ));
                draft.error_code = Some(CctpErrorCode::FeeBoundBelowQuotedFee);
                draft.result_class = CctpQuoteResultClass::Refused;
                return draft;
            }
            cap
        }
        None => fee,
    };
    let max_debit = input.amount.base_units() + fee_bound.base_units();
    let min_received = input.amount.base_units() - fee_bound.base_units();
    draft.fee_bound = Some(fee_bound);
    draft.fee_bound_base_units = Some(fee_bound.base_units());
    draft.max_debit_base_units = Some(max_debit);
    draft.min_received_base_units = Some(min_received);
    draft.net_received_base_units = Some(net_received);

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
        fee_bound: draft.fee_bound,
        protocol_fee_base_units: draft.protocol_fee_base_units,
        fee_bound_base_units: draft.fee_bound_base_units,
        max_debit_base_units: draft.max_debit_base_units,
        min_received_base_units: draft.min_received_base_units,
        net_received_base_units: draft.net_received_base_units,
        quoted_at: draft.quoted_at,
        error_code: draft.error_code,
        missing_reasons: draft.missing_reasons,
        alternatives: draft.alternatives,
        re_quote_allowed: draft.re_quote_allowed,
        mode_result: draft.mode_result,
    }
}
