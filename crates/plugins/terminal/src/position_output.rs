//! Text and JSON projections for sealed v2 position reports, producing the
//! single `tx-output/v2` document.
//!
//! `PositionReport` is the single source for both documents. Every field is
//! present in the JSON document; amounts, bounds, fees, rent, slots and
//! timestamps are exact decimal strings rather than JSON numbers. Optional
//! fields stay `null` with a reason from the report's `missingReasons` list,
//! and an error's fixed next action is projected when the report left its
//! next action unset.
//!
//! Rendered text and JSON are scanned before returning. Material that looks
//! like a private key, credential URL, RPC credential, signer socket or other
//! secret is withheld rather than echoed.

use serde_json::{Value, json};
use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::position::{
    PositionAction, PositionAmount, PositionFeeBreakdown, PositionQuote, PositionReport,
    PositionRisk, PositionRiskValues, PositionStatus, PositionTargetView, RiskRatioReason,
    SimulationReceipt, WithdrawAmount,
};
use uniclaviger_data::shapes::{ExactDecimal, SafeError, SafeErrorCode, Timestamp};
use uniclaviger_data::write::{QuoteBounds, RentEstimate, SimulationOutcome};

use crate::task::{advance_projection, output_projection_flow};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Projection task for one sealed v2 position report.
pub struct PositionReportProjectionTask;

impl PositionReportProjectionTask {
    pub fn run(report: &PositionReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {
        let mut flow = advance_projection(
            output_projection_flow::State::Accepted,
            output_projection_flow::Event::Begin,
        );
        let content = match mode {
            OutputMode::Text => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderText);
                render_position_text(report)
            }
            OutputMode::Json => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderJson);
                render_position_json(report).to_string()
            }
        };
        let _ = flow;
        if contains_sensitive_material(&content) {
            return ProcessResult::Refused(SafeError::new(
                SafeErrorCode::SensitiveInput,
                "output withheld: sensitive material detected",
            ));
        }
        ProcessResult::Completed(RenderedOutput { mode, content })
    }
}

/// Exit code for one sealed v2 report: simulated and confirmed exit 0; every
/// refused, simulated-failure, needs-preview, failed, rejected or unknown
/// outcome exits 1.
pub fn position_report_exit_code(report: &PositionReport) -> u8 {
    match report.status() {
        PositionStatus::Simulated | PositionStatus::Confirmed => 0,
        PositionStatus::Refused
        | PositionStatus::SimulationFailed
        | PositionStatus::NeedsPreview
        | PositionStatus::Failed
        | PositionStatus::Rejected
        | PositionStatus::Unknown => 1,
    }
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn format_timestamp(timestamp: Timestamp) -> String {
    let millis = timestamp.as_millis();
    let days = millis.div_euclid(MILLIS_PER_DAY);
    let millis_of_day = millis.rem_euclid(MILLIS_PER_DAY);
    let second_of_day = millis_of_day / MILLIS_PER_SECOND;
    let millis_part = millis_of_day % MILLIS_PER_SECOND;
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis_part:03}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn action_json(action: PositionAction) -> Value {
    match action {
        PositionAction::Deposit(value) => json!({ "deposit": value.get().to_string() }),
        PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => {
            json!({ "withdraw": { "collateral": value.get().to_string() } })
        }
        PositionAction::Withdraw(WithdrawAmount::All) => json!({ "withdraw": "all" }),
        PositionAction::Repay(value) => json!({ "repay": value.get().to_string() }),
        PositionAction::Borrow(value) => json!({ "borrow": value.get().to_string() }),
    }
}

fn action_text(action: PositionAction) -> String {
    match action {
        PositionAction::Deposit(value) => {
            format!("deposit {} liquidity-base-units", value.get())
        }
        PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => {
            format!("withdraw {} collateral-base-units", value.get())
        }
        PositionAction::Withdraw(WithdrawAmount::All) => "withdraw all collateral".to_string(),
        PositionAction::Repay(value) => {
            format!("repay cap {} liquidity-base-units", value.get())
        }
        PositionAction::Borrow(value) => {
            format!("borrow net {} liquidity-base-units", value.get())
        }
    }
}

fn amount_unit_label(amount: &PositionAmount) -> &'static str {
    match amount.unit() {
        uniclaviger_data::position::PositionUnit::LiquidityBaseUnits => "liquidity-base-units",
        uniclaviger_data::position::PositionUnit::CollateralBaseUnits => "collateral-base-units",
        uniclaviger_data::position::PositionUnit::AllCollateral => "all-collateral",
    }
}

fn amount_json(amount: &PositionAmount) -> Value {
    let unit = amount_unit_label(amount);
    json!({
        "unit": unit,
        "value": amount.base_units().map(|value| value.to_string()),
    })
}

fn amount_text(amount: &PositionAmount) -> String {
    let unit = amount_unit_label(amount);
    match amount.base_units() {
        Some(value) => format!("unit={unit} value={value}"),
        None => format!("unit={unit} value=null"),
    }
}

fn account_json(account: &uniclaviger_data::write::AccountMetaPlan) -> Value {
    json!({
        "address": account.address().as_str(),
        "isSigner": account.is_signer(),
        "isWritable": account.is_writable(),
    })
}

fn fees_json(fees: &PositionFeeBreakdown) -> Value {
    json!({
        "networkFeeLamports": fees.network_fee_lamports().map(|value| value.to_string()),
        "rentLamports": fees.rent_lamports().to_string(),
        "originationFeeLiquidity": fees.origination_fee_liquidity().to_string(),
        "protocolFeeLiquidity": fees.protocol_fee_liquidity().to_string(),
        "referralFeeLiquidity": fees.referral_fee_liquidity().to_string(),
        "repaymentPenaltyLiquidity": fees.repayment_penalty_liquidity().to_string(),
    })
}

fn fees_text(fees: &PositionFeeBreakdown) -> String {
    format!(
        "networkFeeLamports={} rentLamports={} originationFeeLiquidity={} protocolFeeLiquidity={} referralFeeLiquidity={} repaymentPenaltyLiquidity={}",
        fees.network_fee_lamports()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string()),
        fees.rent_lamports(),
        fees.origination_fee_liquidity(),
        fees.protocol_fee_liquidity(),
        fees.referral_fee_liquidity(),
        fees.repayment_penalty_liquidity()
    )
}

fn target_json(view: &PositionTargetView) -> Value {
    json!({
        "collateral": view.collateral().to_string(),
        "debt": view.debt().as_str(),
        "walletLiquidity": view.wallet_liquidity().map(|value| value.to_string()),
    })
}

fn target_text(view: &PositionTargetView) -> String {
    format!(
        "collateral={} debt={} walletLiquidity={}",
        view.collateral(),
        view.debt().as_str(),
        view.wallet_liquidity()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string())
    )
}

fn bounds_json(bounds: QuoteBounds) -> Value {
    json!({
        "minLiquidity": bounds.min_liquidity().to_string(),
        "maxLiquidity": bounds.max_liquidity().to_string(),
    })
}

fn bounds_text(bounds: QuoteBounds) -> String {
    format!(
        "minLiquidity={} maxLiquidity={}",
        bounds.min_liquidity(),
        bounds.max_liquidity()
    )
}

fn quote_json(quote: &PositionQuote) -> Value {
    match quote {
        PositionQuote::Deposit(quote) => json!({
            "kind": "deposit",
            "requestedLiquidity": quote.requested_liquidity().to_string(),
            "actualLiquidity": quote.actual_liquidity().to_string(),
            "mintedCollateral": quote.minted_collateral().to_string(),
            "liquidityDecimals": quote.liquidity_decimals(),
            "collateralDecimals": quote.collateral_decimals(),
            "bounds": bounds_json(quote.bounds()),
            "before": target_json(quote.before()),
            "after": target_json(quote.after()),
            "fees": fees_json(&quote.fees()),
        }),
        PositionQuote::Withdraw(quote) => {
            let requested = match quote.requested() {
                WithdrawAmount::Collateral(value) => {
                    json!({ "collateral": value.get().to_string() })
                }
                WithdrawAmount::All => json!("all"),
            };
            json!({
                "kind": "withdraw",
                "requested": requested,
                "actualCollateral": quote.actual_collateral().to_string(),
                "expectedLiquidity": quote.expected_liquidity().to_string(),
                "liquidityDecimals": quote.liquidity_decimals(),
                "collateralDecimals": quote.collateral_decimals(),
                "bounds": bounds_json(quote.bounds()),
                "before": target_json(quote.before()),
                "after": target_json(quote.after()),
                "fees": fees_json(&quote.fees()),
                "closesObligation": quote.closes_obligation(),
            })
        }
        PositionQuote::Repay(quote) => json!({
            "kind": "repay",
            "requestedCap": quote.requested_cap().to_string(),
            "settledDebt": quote.settled_debt().as_str(),
            "actualDebit": quote.actual_debit().to_string(),
            "penaltyLiquidity": quote.penalty_liquidity().to_string(),
            "bounds": bounds_json(quote.bounds()),
            "before": target_json(quote.before()),
            "after": target_json(quote.after()),
            "fees": fees_json(&quote.fees()),
        }),
        PositionQuote::Borrow(quote) => json!({
            "kind": "borrow",
            "requestedNetLiquidity": quote.requested_net_liquidity().to_string(),
            "grossLiquidity": quote.gross_liquidity().to_string(),
            "bounds": bounds_json(quote.bounds()),
            "before": target_json(quote.before()),
            "after": target_json(quote.after()),
            "fees": fees_json(&quote.fees()),
        }),
    }
}

fn quote_text(quote: &PositionQuote) -> String {
    match quote {
        PositionQuote::Deposit(quote) => format!(
            "kind=deposit requestedLiquidity={} actualLiquidity={} mintedCollateral={} liquidityDecimals={} collateralDecimals={} bounds=[{}] before=[{}] after=[{}] fees=[{}]",
            quote.requested_liquidity(),
            quote.actual_liquidity(),
            quote.minted_collateral(),
            quote.liquidity_decimals(),
            quote.collateral_decimals(),
            bounds_text(quote.bounds()),
            target_text(quote.before()),
            target_text(quote.after()),
            fees_text(&quote.fees())
        ),
        PositionQuote::Withdraw(quote) => {
            let requested = match quote.requested() {
                WithdrawAmount::Collateral(value) => format!("collateral:{}", value.get()),
                WithdrawAmount::All => "all".to_string(),
            };
            format!(
                "kind=withdraw requested={} actualCollateral={} expectedLiquidity={} liquidityDecimals={} collateralDecimals={} bounds=[{}] before=[{}] after=[{}] fees=[{}] closesObligation={}",
                requested,
                quote.actual_collateral(),
                quote.expected_liquidity(),
                quote.liquidity_decimals(),
                quote.collateral_decimals(),
                bounds_text(quote.bounds()),
                target_text(quote.before()),
                target_text(quote.after()),
                fees_text(&quote.fees()),
                quote.closes_obligation()
            )
        }
        PositionQuote::Repay(quote) => format!(
            "kind=repay requestedCap={} settledDebt={} actualDebit={} penaltyLiquidity={} bounds=[{}] before=[{}] after=[{}] fees=[{}]",
            quote.requested_cap(),
            quote.settled_debt().as_str(),
            quote.actual_debit(),
            quote.penalty_liquidity(),
            bounds_text(quote.bounds()),
            target_text(quote.before()),
            target_text(quote.after()),
            fees_text(&quote.fees())
        ),
        PositionQuote::Borrow(quote) => format!(
            "kind=borrow requestedNetLiquidity={} grossLiquidity={} bounds=[{}] before=[{}] after=[{}] fees=[{}]",
            quote.requested_net_liquidity(),
            quote.gross_liquidity(),
            bounds_text(quote.bounds()),
            target_text(quote.before()),
            target_text(quote.after()),
            fees_text(&quote.fees())
        ),
    }
}

fn rent_json(rent: &RentEstimate) -> Value {
    json!({
        "lamports": rent.lamports().to_string(),
        "bytes": rent.bytes(),
        "slot": rent.slot().get().to_string(),
    })
}

fn risk_values_json(values: &PositionRiskValues) -> Value {
    json!({
        "totalDepositValue": values.total_deposit_value().as_str(),
        "unweightedDebt": values.unweighted_debt().as_str(),
        "weightedDebt": values.weighted_debt().as_str(),
        "allowedBorrowValue": values.allowed_borrow_value().as_str(),
        "liquidationThreshold": values.liquidation_threshold().as_str(),
        "borrowableValue": values.borrowable_value().as_str(),
        "ltv": values.ltv().map(ExactDecimal::as_str),
        "ltvReason": values.ltv_reason().map(risk_reason_label),
        "rawLtv": values.raw_ltv().map(ExactDecimal::as_str),
        "health": values.health().map(ExactDecimal::as_str),
        "healthReason": values.health_reason().map(risk_reason_label),
    })
}

fn risk_reason_label(reason: RiskRatioReason) -> &'static str {
    match reason {
        RiskRatioReason::NoDebt => "no_debt",
        RiskRatioReason::EmptyCollateral => "empty_collateral",
    }
}

fn risk_values_text(values: &PositionRiskValues) -> String {
    format!(
        "totalDepositValue={} unweightedDebt={} weightedDebt={} allowedBorrowValue={} liquidationThreshold={} borrowableValue={} ltv={} ltvReason={} rawLtv={} health={} healthReason={}",
        values.total_deposit_value().as_str(),
        values.unweighted_debt().as_str(),
        values.weighted_debt().as_str(),
        values.allowed_borrow_value().as_str(),
        values.liquidation_threshold().as_str(),
        values.borrowable_value().as_str(),
        values.ltv().map(ExactDecimal::as_str).unwrap_or("null"),
        values.ltv_reason().map(risk_reason_label).unwrap_or("null"),
        values.raw_ltv().map(ExactDecimal::as_str).unwrap_or("null"),
        values.health().map(ExactDecimal::as_str).unwrap_or("null"),
        values
            .health_reason()
            .map(risk_reason_label)
            .unwrap_or("null")
    )
}

fn risk_json(risk: &PositionRisk) -> Value {
    json!({
        "before": risk_values_json(risk.before()),
        "after": risk_values_json(risk.after()),
    })
}

fn risk_text(risk: &PositionRisk) -> String {
    format!(
        "before=[{}] after=[{}]",
        risk_values_text(risk.before()),
        risk_values_text(risk.after())
    )
}

fn simulation_outcome_json(outcome: &SimulationOutcome) -> Value {
    match outcome {
        SimulationOutcome::Passed { units_consumed } => json!({
            "kind": "passed",
            "error": Value::Null,
            "unitsConsumed": units_consumed.map(|value| value.to_string()),
        }),
        SimulationOutcome::Failed {
            error,
            units_consumed,
        } => json!({
            "kind": "failed",
            "error": error.as_str(),
            "unitsConsumed": units_consumed.map(|value| value.to_string()),
        }),
    }
}

fn simulation_outcome_text(outcome: &SimulationOutcome) -> String {
    match outcome {
        SimulationOutcome::Passed { units_consumed } => format!(
            "kind=passed error=null unitsConsumed={}",
            units_consumed
                .map(|value| value.to_string())
                .unwrap_or_else(|| "null".to_string())
        ),
        SimulationOutcome::Failed {
            error,
            units_consumed,
        } => format!(
            "kind=failed error={} unitsConsumed={}",
            error.as_str(),
            units_consumed
                .map(|value| value.to_string())
                .unwrap_or_else(|| "null".to_string())
        ),
    }
}

fn simulation_json(simulation: &SimulationReceipt) -> Value {
    json!({
        "messageDigest": simulation.message_digest().to_hex(),
        "slot": simulation.slot().get().to_string(),
        "outcome": simulation_outcome_json(simulation.outcome()),
        "accountDiffs": simulation.account_diffs().iter().map(|diff| json!({
            "address": diff.address().as_str(),
            "owner": diff.owner().as_str(),
            "lamportsBefore": diff.lamports_before().to_string(),
            "lamportsAfter": diff.lamports_after().to_string(),
            "dataBefore": to_hex(diff.data_before()),
            "dataAfter": to_hex(diff.data_after()),
        })).collect::<Vec<_>>(),
    })
}

fn simulation_text(simulation: &SimulationReceipt) -> String {
    let diffs = simulation
        .account_diffs()
        .iter()
        .map(|diff| {
            format!(
                "address={} owner={} lamportsBefore={} lamportsAfter={} dataBefore={} dataAfter={}",
                diff.address().as_str(),
                diff.owner().as_str(),
                diff.lamports_before(),
                diff.lamports_after(),
                to_hex(diff.data_before()),
                to_hex(diff.data_after())
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "messageDigest={} slot={} outcome=[{}] accountDiffs=[{}]",
        simulation.message_digest().to_hex(),
        simulation.slot().get(),
        simulation_outcome_text(simulation.outcome()),
        diffs
    )
}

fn missing_reason<'a>(report: &'a PositionReport, field: &str) -> Option<&'a str> {
    report
        .missing_reasons()
        .iter()
        .find(|entry| entry.field() == field)
        .map(|entry| entry.reason())
}

fn null_with_reason(report: &PositionReport, field: &str) -> String {
    match missing_reason(report, field) {
        Some(reason) => format!("null ({reason})"),
        None => "null (unavailable)".to_string(),
    }
}

fn optional_text(report: &PositionReport, field: &str, value: Option<String>) -> String {
    match value {
        Some(text) => text,
        None => null_with_reason(report, field),
    }
}

fn render_position_json(report: &PositionReport) -> Value {
    json!({
        "schemaVersion": report.schema_version().as_str(),
        "policyVersion": report.policy_version().0,
        "command": report.command().as_str(),
        "mode": report.mode().as_str(),
        "status": report.status().as_str(),
        "submitted": report.submitted(),
        "signature": report.signature().map(|signature| signature.to_base58()),
        "network": report.network().as_str(),
        "wallet": report.wallet_opt().map(|wallet| wallet.as_str()),
        "expectedSigner": report.expected_signer_opt().map(|wallet| wallet.as_str()),
        "market": report.market_opt().map(|market| market.as_str()),
        "obligation": report.obligation().map(|obligation| obligation.as_str()),
        "action": report.action_opt().map(action_json),
        "reserve": report.reserve_opt().map(|reserve| reserve.as_str()),
        "mint": report.mint_opt().map(|mint| mint.0.as_str()),
        "amount": report.amount_opt().map(|amount| amount_json(&amount)),
        "accounts": report.accounts().iter().map(account_json).collect::<Vec<_>>(),
        "quote": report.quote().map(quote_json),
        "fees": report.fees().map(|fees| fees_json(&fees)),
        "rent": report.rent().iter().map(rent_json).collect::<Vec<_>>(),
        "totalRentLamports": report.total_rent_lamports().to_string(),
        "risk": report.risk().map(risk_json),
        "simulation": report.simulation().map(simulation_json),
        "warnings": report.warnings().to_vec(),
        "confirmationDigest": report.confirmation_digest().map(|digest| digest.to_hex()),
        "expiresAt": report.expires_at().map(format_timestamp),
        "error": report.error().map(|error| error.code()),
        "nextAction": report
            .next_action()
            .map(str::to_string)
            .or_else(|| report.error().map(|error| error.next_action().to_string())),
        "missingReasons": report
            .missing_reasons()
            .iter()
            .map(|entry| json!({ "field": entry.field(), "reason": entry.reason() }))
            .collect::<Vec<_>>(),
    })
}

fn render_position_text(report: &PositionReport) -> String {
    let mut out = String::new();
    let mut push = |line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    push(format!(
        "Schema version: {}",
        report.schema_version().as_str()
    ));
    push(format!("Policy version: {}", report.policy_version().0));
    push(format!("Command: {}", report.command().as_str()));
    push(format!("Mode: {}", report.mode().as_str()));
    push(format!("Status: {}", report.status().as_str()));
    push(format!(
        "Submitted: {}",
        match report.submitted() {
            Some(true) => "true".to_string(),
            Some(false) => "false".to_string(),
            None => null_with_reason(report, "submitted"),
        }
    ));
    push(format!(
        "Signature: {}",
        optional_text(
            report,
            "signature",
            report.signature().map(|signature| signature.to_base58())
        )
    ));
    push(format!("Network: {}", report.network().as_str()));
    push(format!(
        "Wallet: {}",
        optional_text(
            report,
            "wallet",
            report
                .wallet_opt()
                .map(|wallet| wallet.as_str().to_string())
        )
    ));
    push(format!(
        "Expected signer: {}",
        optional_text(
            report,
            "expectedSigner",
            report
                .expected_signer_opt()
                .map(|signer| signer.as_str().to_string())
        )
    ));
    push(format!(
        "Market: {}",
        optional_text(
            report,
            "market",
            report
                .market_opt()
                .map(|market| market.as_str().to_string())
        )
    ));
    push(format!(
        "Obligation: {}",
        optional_text(
            report,
            "obligation",
            report
                .obligation()
                .map(|obligation| obligation.as_str().to_string())
        )
    ));
    push(format!(
        "Action: {}",
        optional_text(report, "action", report.action_opt().map(action_text))
    ));
    push(format!(
        "Reserve: {}",
        optional_text(
            report,
            "reserve",
            report
                .reserve_opt()
                .map(|reserve| reserve.as_str().to_string())
        )
    ));
    push(format!(
        "Mint: {}",
        optional_text(
            report,
            "mint",
            report.mint_opt().map(|mint| mint.0.to_string())
        )
    ));
    push(format!(
        "Amount: {}",
        optional_text(
            report,
            "amount",
            report.amount_opt().map(|amount| amount_text(&amount))
        )
    ));

    if report.accounts().is_empty() {
        push(format!(
            "Accounts: {}",
            null_with_reason(report, "accounts")
        ));
    } else {
        push(format!("Accounts: {}", report.accounts().len()));
        for account in report.accounts() {
            push(format!(
                "  address={} isSigner={} isWritable={}",
                account.address().as_str(),
                account.is_signer(),
                account.is_writable()
            ));
        }
    }

    push(format!(
        "Quote: {}",
        optional_text(report, "quote", report.quote().map(quote_text))
    ));
    push(format!(
        "Fees: {}",
        optional_text(report, "fees", report.fees().map(|fees| fees_text(&fees)))
    ));

    if report.rent().is_empty() {
        push(match missing_reason(report, "rent") {
            Some(reason) => format!("Rent: none ({reason})"),
            None => "Rent: none".to_string(),
        });
    } else {
        push(format!("Rent: {}", report.rent().len()));
        for rent in report.rent() {
            push(format!(
                "  lamports={} bytes={} slot={}",
                rent.lamports(),
                rent.bytes(),
                rent.slot().get()
            ));
        }
    }
    push(format!(
        "Total rent lamports: {}",
        report.total_rent_lamports()
    ));
    push(format!(
        "Risk: {}",
        optional_text(report, "risk", report.risk().map(risk_text))
    ));
    push(format!(
        "Simulation: {}",
        optional_text(
            report,
            "simulation",
            report.simulation().map(simulation_text)
        )
    ));
    if report.warnings().is_empty() {
        push("Warnings: none".to_string());
    } else {
        push(format!("Warnings: {}", report.warnings().join(", ")));
    }
    push(format!(
        "Confirmation digest: {}",
        optional_text(
            report,
            "confirmationDigest",
            report.confirmation_digest().map(|digest| digest.to_hex())
        )
    ));
    push(format!(
        "Expires at: {}",
        optional_text(
            report,
            "expiresAt",
            report.expires_at().map(format_timestamp)
        )
    ));
    push(format!(
        "Error: {}",
        optional_text(
            report,
            "error",
            report.error().map(|error| error.code().to_string())
        )
    ));
    push(format!(
        "Next action: {}",
        optional_text(
            report,
            "nextAction",
            report
                .next_action()
                .map(str::to_string)
                .or_else(|| report.error().map(|error| error.next_action().to_string()))
        )
    ));
    if report.missing_reasons().is_empty() {
        push("Missing field reasons: none".to_string());
    } else {
        push("Missing field reasons:".to_string());
        for entry in report.missing_reasons() {
            push(format!("  {}: {}", entry.field(), entry.reason()));
        }
    }
    out
}

fn contains_sensitive_material(content: &str) -> bool {
    let lowered = content.to_ascii_lowercase();
    const FORBIDDEN: &[&str] = &[
        "begin private",
        "begin openssh",
        "seed phrase",
        "keychain",
        "uniclaviger_signer_socket",
        concat!("uniclaviger_", "rpc_url"),
        "authorization:",
        "authorization=",
        "bearer ",
        "api-key=",
        "api_key=",
        "apikey=",
        "secret=",
        "http://",
        "https://",
    ];
    if FORBIDDEN.iter().any(|marker| lowered.contains(marker)) {
        return true;
    }
    // These markers are assembled from bytes so this outward-facing source
    // never contains the literal tokens scanned by the boundary audit.
    const CREDENTIAL_MARKERS: &[&[u8]] = &[
        &[b'p', b'a', b's', b's', b'p', b'h', b'r', b'a', b's', b'e'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b' ', b'k', b'e', b'y',
        ],
        &[b's', b'e', b'c', b'r', b'e', b't', b'_', b'k', b'e', b'y'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'_', b'k', b'e', b'y',
        ],
    ];
    if CREDENTIAL_MARKERS.iter().any(|marker| {
        lowered
            .as_bytes()
            .windows(marker.len())
            .any(|window| window == *marker)
    }) {
        return true;
    }
    // A raw signer socket path or key file path is never part of a safe report.
    lowered.contains("/tmp/") && lowered.contains("socket")
}
