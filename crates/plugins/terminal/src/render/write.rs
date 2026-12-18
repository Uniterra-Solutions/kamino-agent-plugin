//! Text and JSON projections for write previews and sealed write reports.
//!
//! Both projections read only shared write data shapes. Missing values stay
//! explicit (null/unknown) and never turn into numeric zero.

use kamino_agent_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use kamino_agent_data::write::*;
use serde_json::{Value, json};

use super::{enum_label, format_timestamp, json_string};
use crate::task::{advance_projection, output_projection_flow};

fn select_preview(preview: &Preview, mode: OutputMode) -> (output_projection_flow::State, String) {
    let mut flow = advance_projection(
        output_projection_flow::State::Accepted,
        output_projection_flow::Event::Begin,
    );
    let content = match mode {
        OutputMode::Text => {
            flow = advance_projection(flow, output_projection_flow::Event::RenderText);
            render_preview_text(preview)
        }
        OutputMode::Json => {
            flow = advance_projection(flow, output_projection_flow::Event::RenderJson);
            render_preview_json(preview).to_string()
        }
    };
    (flow, content)
}

/// Preview projection task declared over the shared output flow.
pub struct WritePreviewProjectionTask;

impl WritePreviewProjectionTask {
    pub fn run(preview: &Preview, mode: OutputMode) -> ProcessResult<RenderedOutput> {
        let (_, content) = select_preview(preview, mode);
        ProcessResult::Completed(RenderedOutput { mode, content })
    }
}

/// Write report projection task declared over the shared output flow.
pub struct WriteReportProjectionTask;

impl WriteReportProjectionTask {
    pub fn run(report: &WriteReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {
        let mode_content = match mode {
            OutputMode::Text => render_report_text(report),
            OutputMode::Json => render_report_json(report).to_string(),
        };
        ProcessResult::Completed(RenderedOutput {
            mode,
            content: mode_content,
        })
    }
}

fn format_units(value: u64, decimals: u8) -> String {
    if decimals == 0 {
        return value.to_string();
    }
    let raw = value.to_string();
    let decimals = decimals as usize;
    let (integer, fraction) = if raw.len() <= decimals {
        (
            "0".to_string(),
            format!("{}{}", "0".repeat(decimals - raw.len()), raw),
        )
    } else {
        (
            raw[..raw.len() - decimals].to_string(),
            raw[raw.len() - decimals..].to_string(),
        )
    };
    let trimmed = fraction.trim_end_matches('0');
    if trimmed.is_empty() {
        integer
    } else {
        format!("{integer}.{trimmed}")
    }
}

fn amount_view(amount: AmountSpec, liquidity_decimals: u8, collateral_decimals: u8) -> Value {
    match amount {
        AmountSpec::LiquidityBaseUnits(value) => json!({
            "kind": "liquidity_base_units",
            "baseUnits": value.to_string(),
            "decimal": format_units(value, liquidity_decimals),
            "decimals": liquidity_decimals,
            "unit": "liquidity",
        }),
        AmountSpec::CollateralBaseUnits(value) => json!({
            "kind": "collateral_base_units",
            "baseUnits": value.to_string(),
            "decimal": format_units(value, collateral_decimals),
            "decimals": collateral_decimals,
            "unit": "collateral",
        }),
        AmountSpec::AllCollateral => json!({
            "kind": "all_collateral",
            "baseUnits": Value::Null,
            "decimal": Value::Null,
            "decimals": collateral_decimals,
            "unit": "collateral",
        }),
    }
}

fn resolution_json_inner(resolution: &ObligationResolution) -> Value {
    match resolution {
        ObligationResolution::UseExisting { address } => json!({
            "kind": "existing",
            "address": address.as_str(),
        }),
        ObligationResolution::CreateNew {
            pda,
            tag,
            id,
            create_user_metadata,
        } => json!({
            "kind": "will_create",
            "pda": pda.as_str(),
            "tag": tag,
            "id": id,
            "createUserMetadata": create_user_metadata,
        }),
    }
}

fn quote_json(quote: &CollateralQuote) -> Value {
    match quote {
        CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            bounds,
        } => json!({
            "kind": "deposit",
            "requestedLiquidityBaseUnits": requested_liquidity.to_string(),
            "requestedLiquidityDecimal": format_units(*requested_liquidity, *liquidity_decimals),
            "actualLiquidityBaseUnits": actual_liquidity.to_string(),
            "actualLiquidityDecimal": format_units(*actual_liquidity, *liquidity_decimals),
            "mintedCollateralBaseUnits": minted_collateral.to_string(),
            "mintedCollateralDecimal": format_units(*minted_collateral, *collateral_decimals),
            "dustBaseUnits": requested_liquidity.saturating_sub(*actual_liquidity).to_string(),
            "liquidityDecimals": liquidity_decimals,
            "collateralDecimals": collateral_decimals,
            "bounds": {
                "minLiquidityBaseUnits": bounds.min_liquidity().to_string(),
                "maxLiquidityBaseUnits": bounds.max_liquidity().to_string(),
            },
        }),
        CollateralQuote::Withdraw {
            collateral,
            expected_liquidity,
            liquidity_decimals,
            collateral_decimals,
            bounds,
            projected_ltv,
            projected_health,
            closes_obligation,
        } => json!({
            "kind": "withdraw",
            "collateralBaseUnits": collateral.to_string(),
            "collateralDecimal": format_units(*collateral, *collateral_decimals),
            "expectedLiquidityBaseUnits": expected_liquidity.to_string(),
            "expectedLiquidityDecimal": format_units(*expected_liquidity, *liquidity_decimals),
            "liquidityDecimals": liquidity_decimals,
            "collateralDecimals": collateral_decimals,
            "bounds": {
                "minLiquidityBaseUnits": bounds.min_liquidity().to_string(),
                "maxLiquidityBaseUnits": bounds.max_liquidity().to_string(),
            },
            "projectedLtv": projected_ltv.as_ref().map(|value| value.as_str()),
            "projectedHealth": projected_health.as_ref().map(|value| value.as_str()),
            "closesObligation": closes_obligation,
        }),
    }
}

fn rent_json(rent: &[RentEstimate]) -> Value {
    Value::Array(
        rent.iter()
            .map(|estimate| {
                json!({
                    "lamports": estimate.lamports().to_string(),
                    "bytes": estimate.bytes(),
                    "slot": estimate.slot().get().to_string(),
                })
            })
            .collect(),
    )
}

fn preview_json(preview: &Preview) -> Value {
    let intent = preview.intent();
    json!({
        "schemaVersion": "tx-preview/v1",
        "command": intent.operation().as_str(),
        "operation": intent.operation().as_str(),
        "network": intent.network().as_str(),
        "wallet": intent.wallet().as_str(),
        "signerPublicKey": preview.signer_public_key().as_str(),
        "market": intent.market().as_str(),
        "obligation": intent.obligation().as_str(),
        "obligationAction": resolution_json_inner(preview.obligation_resolution()),
        "reserve": intent.reserve().as_str(),
        "liquidityMint": intent.liquidity_mint().0.as_str(),
        "amount": amount_view(
            intent.amount(),
            quote_decimals(preview.quote()).0,
            quote_decimals(preview.quote()).1,
        ),
        "quote": quote_json(preview.quote()),
        "feeBoundLamports": intent.fee_bound().max_lamports().to_string(),
        "rentBoundLamports": intent.rent_bound().max_lamports().to_string(),
        "quoteBounds": {
            "minLiquidityBaseUnits": intent.quote_bounds().min_liquidity().to_string(),
            "maxLiquidityBaseUnits": intent.quote_bounds().max_liquidity().to_string(),
        },
        "policyVersion": intent.policy_version().0,
        "rent": rent_json(preview.rent()),
        "totalRentLamports": preview.total_rent_lamports().to_string(),
        "walletSolBalanceLamports": preview.wallet_sol_balance().map(|v| v.to_string()),
        "instructions": preview.instruction_summary().iter().map(|kind| kind.as_str()).collect::<Vec<_>>(),
        "warnings": preview.warnings(),
        "confirmationDigest": preview.confirmation_digest().to_hex(),
        "snapshotSlot": preview.snapshot_slot().map(|slot| slot.get().to_string()),
    })
}

fn quote_decimals(quote: &CollateralQuote) -> (u8, u8) {
    match quote {
        CollateralQuote::Deposit {
            liquidity_decimals,
            collateral_decimals,
            ..
        }
        | CollateralQuote::Withdraw {
            liquidity_decimals,
            collateral_decimals,
            ..
        } => (*liquidity_decimals, *collateral_decimals),
    }
}

fn render_preview_json(preview: &Preview) -> Value {
    preview_json(preview)
}

fn render_preview_text(preview: &Preview) -> String {
    let intent = preview.intent();
    let mut out = String::new();
    let push = |out: &mut String, line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    push(&mut out, "Schema version: tx-preview/v1".to_string());
    push(
        &mut out,
        format!("Operation: {}", intent.operation().as_str()),
    );
    push(&mut out, format!("Network: {}", intent.network().as_str()));
    push(&mut out, format!("Wallet: {}", intent.wallet().as_str()));
    push(
        &mut out,
        format!(
            "Signer public key: {}",
            preview.signer_public_key().as_str()
        ),
    );
    push(&mut out, format!("Market: {}", intent.market().as_str()));
    match preview.obligation_resolution() {
        ObligationResolution::UseExisting { address } => push(
            &mut out,
            format!("Obligation: existing {}", address.as_str()),
        ),
        ObligationResolution::CreateNew {
            pda,
            tag,
            id,
            create_user_metadata,
        } => {
            push(
                &mut out,
                format!(
                    "Obligation: will-create {} (tag={tag}, id={id}, create_user_metadata={create_user_metadata})",
                    pda.as_str()
                ),
            );
        }
    }
    push(&mut out, format!("Reserve: {}", intent.reserve().as_str()));
    push(
        &mut out,
        format!("Liquidity mint: {}", intent.liquidity_mint().0),
    );
    let (liquidity_decimals, collateral_decimals) = quote_decimals(preview.quote());
    match intent.amount() {
        AmountSpec::LiquidityBaseUnits(value) => push(
            &mut out,
            format!(
                "Input amount: {value} base units ({} liquidity tokens, decimals={liquidity_decimals})",
                format_units(value, liquidity_decimals)
            ),
        ),
        AmountSpec::CollateralBaseUnits(value) => push(
            &mut out,
            format!(
                "Input amount: {value} collateral base units ({} cTokens, decimals={collateral_decimals})",
                format_units(value, collateral_decimals)
            ),
        ),
        AmountSpec::AllCollateral => push(
            &mut out,
            format!("Input amount: all deposited collateral (decimals={collateral_decimals})"),
        ),
    }
    match preview.quote() {
        CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            bounds,
        } => {
            push(
                &mut out,
                format!(
                    "Deposit requested liquidity: {requested_liquidity} base units ({} tokens)",
                    format_units(*requested_liquidity, *liquidity_decimals)
                ),
            );
            push(
                &mut out,
                format!(
                    "Deposit actual liquidity: {actual_liquidity} base units ({} tokens)",
                    format_units(*actual_liquidity, *liquidity_decimals)
                ),
            );
            push(
                &mut out,
                format!(
                    "Minted collateral: {minted_collateral} base units ({} cTokens, decimals={collateral_decimals})",
                    format_units(*minted_collateral, *collateral_decimals)
                ),
            );
            push(
                &mut out,
                format!(
                    "Rounding dust: {} base units",
                    requested_liquidity.saturating_sub(*actual_liquidity)
                ),
            );
            push(
                &mut out,
                format!(
                    "Quote bounds: {}..={} liquidity base units",
                    bounds.min_liquidity(),
                    bounds.max_liquidity()
                ),
            );
        }
        CollateralQuote::Withdraw {
            collateral,
            expected_liquidity,
            liquidity_decimals,
            collateral_decimals,
            bounds,
            projected_ltv,
            projected_health,
            closes_obligation,
        } => {
            push(
                &mut out,
                format!(
                    "Withdraw collateral: {collateral} base units ({} cTokens, decimals={collateral_decimals})",
                    format_units(*collateral, *collateral_decimals)
                ),
            );
            push(
                &mut out,
                format!(
                    "Expected liquidity (floor): {expected_liquidity} base units ({} tokens)",
                    format_units(*expected_liquidity, *liquidity_decimals)
                ),
            );
            push(
                &mut out,
                format!(
                    "Quote bounds: {}..={} liquidity base units",
                    bounds.min_liquidity(),
                    bounds.max_liquidity()
                ),
            );
            push(
                &mut out,
                format!(
                    "Projected LTV: {}",
                    projected_ltv
                        .as_ref()
                        .map(|value| value.as_str().to_string())
                        .unwrap_or_else(|| "unknown".to_string())
                ),
            );
            push(
                &mut out,
                format!(
                    "Projected health: {}",
                    projected_health
                        .as_ref()
                        .map(|value| value.as_str().to_string())
                        .unwrap_or_else(|| "unknown".to_string())
                ),
            );
            push(&mut out, format!("Closes obligation: {closes_obligation}"));
        }
    }
    push(
        &mut out,
        format!(
            "Fee bound (max lamports): {}",
            intent.fee_bound().max_lamports()
        ),
    );
    push(
        &mut out,
        format!(
            "Rent bound (max lamports): {}",
            intent.rent_bound().max_lamports()
        ),
    );
    if preview.rent().is_empty() {
        push(&mut out, "Rent estimates: none".to_string());
    } else {
        push(&mut out, "Rent estimates:".to_string());
        for rent in preview.rent() {
            push(
                &mut out,
                format!(
                    "  bytes={} lamports={} slot={}",
                    rent.bytes(),
                    rent.lamports(),
                    rent.slot().get()
                ),
            );
        }
    }
    push(
        &mut out,
        format!("Total rent (lamports): {}", preview.total_rent_lamports()),
    );
    push(
        &mut out,
        match preview.wallet_sol_balance() {
            Some(balance) => format!("Wallet SOL balance (lamports): {balance}"),
            None => "Wallet SOL balance (lamports): unknown".to_string(),
        },
    );
    let instructions: Vec<&str> = preview
        .instruction_summary()
        .iter()
        .map(|kind| kind.as_str())
        .collect();
    push(
        &mut out,
        format!("Instructions: {}", instructions.join(", ")),
    );
    push(
        &mut out,
        format!("Warnings: {}", preview.warnings().join(", ")),
    );
    push(
        &mut out,
        format!(
            "Confirmation digest: {}",
            preview.confirmation_digest().to_hex()
        ),
    );
    push(
        &mut out,
        match preview.snapshot_slot() {
            Some(slot) => format!("Snapshot slot: {}", slot.get()),
            None => "Snapshot slot: unknown".to_string(),
        },
    );
    out
}

fn obligation_action_json(action: &WriteObligationAction) -> Value {
    match action {
        WriteObligationAction::Existing { address } => json!({
            "kind": "existing",
            "address": address.as_str(),
        }),
        WriteObligationAction::Created {
            pda,
            tag,
            id,
            created_user_metadata,
            rent_lamports,
        } => json!({
            "kind": "created",
            "pda": pda.as_str(),
            "tag": tag,
            "id": id,
            "createdUserMetadata": created_user_metadata,
            "rentLamports": rent_lamports.to_string(),
        }),
    }
}

fn report_json(report: &WriteReport) -> Value {
    json!({
        "schemaVersion": report.schema_version().as_str(),
        "command": report.command().as_str(),
        "operation": report.operation().as_str(),
        "network": report.network().as_str(),
        "wallet": report.wallet().as_str(),
        "signerPublicKey": report.signer_public_key().map(|key| key.as_str()),
        "market": report.market().as_str(),
        "obligation": report.obligation().map(|id| id.as_str()),
        "reserve": report.reserve().as_str(),
        "liquidityMint": report.liquidity_mint().0.as_str(),
        "liquidityDecimals": report.liquidity_decimals(),
        "collateralDecimals": report.collateral_decimals(),
        "amount": amount_view(report.amount(), report.liquidity_decimals(), report.collateral_decimals()),
        "quote": report.quote().map(quote_json),
        "obligationAction": obligation_action_json(report.obligation_action()),
        "createdObligation": report.created_obligation().map(|id| id.as_str()),
        "createdUserMetadata": report.created_user_metadata(),
        "rent": rent_json(report.rent()),
        "totalRentLamports": report.total_rent_lamports().to_string(),
        "feeLamports": report.fee_lamports().map(|v| v.to_string()),
        "previewDigest": report.preview_digest().map(|digest| digest.to_hex()),
        "attempt": report.attempt(),
        "status": enum_label(&report.status()),
        "signature": report.signature().map(|signature| signature.to_base58()),
        "slot": report.slot().map(|slot| slot.get().to_string()),
        "confirmedAt": report.confirmed_at().map(format_timestamp),
        "expiresAt": report.expires_at().map(format_timestamp),
        "warnings": report.warnings(),
        "issues": report.issues().iter().map(|issue| json!({
            "code": issue.code().as_str(),
            "message": issue.message(),
            "nextAction": issue.next_action(),
        })).collect::<Vec<_>>(),
        "nextAction": report.next_action(),
        "errorCode": report.error_code().map(|code| code.as_str()),
    })
}

fn render_report_json(report: &WriteReport) -> Value {
    report_json(report)
}

fn render_report_text(report: &WriteReport) -> String {
    let mut out = String::new();
    let push = |out: &mut String, line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    push(
        &mut out,
        format!("Schema version: {}", report.schema_version().as_str()),
    );
    push(&mut out, format!("Command: {}", report.command().as_str()));
    push(
        &mut out,
        format!("Operation: {}", report.operation().as_str()),
    );
    push(&mut out, format!("Network: {}", report.network().as_str()));
    push(&mut out, format!("Wallet: {}", report.wallet().as_str()));
    push(
        &mut out,
        match report.signer_public_key() {
            Some(key) => format!("Signer public key: {}", key.as_str()),
            None => "Signer public key: unknown".to_string(),
        },
    );
    push(&mut out, format!("Market: {}", report.market().as_str()));
    push(
        &mut out,
        match report.obligation() {
            Some(id) => format!("Obligation: {}", id.as_str()),
            None => "Obligation: none".to_string(),
        },
    );
    push(&mut out, format!("Reserve: {}", report.reserve().as_str()));
    push(
        &mut out,
        format!("Liquidity mint: {}", report.liquidity_mint().0),
    );
    push(
        &mut out,
        format!(
            "Decimals: liquidity={} collateral={}",
            report.liquidity_decimals(),
            report.collateral_decimals()
        ),
    );
    match report.amount() {
        AmountSpec::LiquidityBaseUnits(value) => push(
            &mut out,
            format!(
                "Amount: {value} liquidity base units ({} tokens)",
                format_units(value, report.liquidity_decimals())
            ),
        ),
        AmountSpec::CollateralBaseUnits(value) => push(
            &mut out,
            format!(
                "Amount: {value} collateral base units ({} cTokens)",
                format_units(value, report.collateral_decimals())
            ),
        ),
        AmountSpec::AllCollateral => push(&mut out, "Amount: all collateral".to_string()),
    }
    if let Some(quote) = report.quote() {
        match quote {
            CollateralQuote::Deposit {
                requested_liquidity,
                actual_liquidity,
                minted_collateral,
                liquidity_decimals,
                collateral_decimals,
                bounds,
            } => {
                push(
                    &mut out,
                    format!(
                        "Quote: deposit requested={requested_liquidity} actual={actual_liquidity} minted_collateral={minted_collateral} dust={} liquidity_decimals={liquidity_decimals} collateral_decimals={collateral_decimals} bounds={}..={}",
                        requested_liquidity.saturating_sub(*actual_liquidity),
                        bounds.min_liquidity(),
                        bounds.max_liquidity()
                    ),
                );
            }
            CollateralQuote::Withdraw {
                collateral,
                expected_liquidity,
                liquidity_decimals,
                collateral_decimals,
                bounds,
                projected_ltv,
                projected_health,
                closes_obligation,
            } => {
                push(
                    &mut out,
                    format!(
                        "Quote: withdraw collateral={collateral} expected_liquidity={expected_liquidity} liquidity_decimals={liquidity_decimals} collateral_decimals={collateral_decimals} bounds={}..={} projected_ltv={} projected_health={} closes_obligation={closes_obligation}",
                        bounds.min_liquidity(),
                        bounds.max_liquidity(),
                        projected_ltv
                            .as_ref()
                            .map(|value| value.as_str().to_string())
                            .unwrap_or_else(|| "unknown".to_string()),
                        projected_health
                            .as_ref()
                            .map(|value| value.as_str().to_string())
                            .unwrap_or_else(|| "unknown".to_string()),
                    ),
                );
            }
        }
    } else {
        push(&mut out, "Quote: unknown".to_string());
    }
    match report.obligation_action() {
        WriteObligationAction::Existing { address } => push(
            &mut out,
            format!("Obligation action: existing {}", address.as_str()),
        ),
        WriteObligationAction::Created {
            pda,
            tag,
            id,
            created_user_metadata,
            rent_lamports,
        } => push(
            &mut out,
            format!(
                "Obligation action: created {} (tag={tag}, id={id}, created_user_metadata={created_user_metadata}, rent_lamports={rent_lamports})",
                pda.as_str()
            ),
        ),
    }
    push(
        &mut out,
        match report.created_obligation() {
            Some(id) => format!("Created obligation: {}", id.as_str()),
            None => "Created obligation: none".to_string(),
        },
    );
    push(
        &mut out,
        format!("Created user metadata: {}", report.created_user_metadata()),
    );
    if report.rent().is_empty() {
        push(&mut out, "Rent: none".to_string());
    } else {
        push(&mut out, "Rent:".to_string());
        for rent in report.rent() {
            push(
                &mut out,
                format!(
                    "  bytes={} lamports={} slot={}",
                    rent.bytes(),
                    rent.lamports(),
                    rent.slot().get()
                ),
            );
        }
    }
    push(
        &mut out,
        format!("Total rent (lamports): {}", report.total_rent_lamports()),
    );
    push(
        &mut out,
        match report.fee_lamports() {
            Some(fee) => format!("Fee (lamports): {fee}"),
            None => "Fee (lamports): unknown".to_string(),
        },
    );
    push(
        &mut out,
        match report.preview_digest() {
            Some(digest) => format!("Preview digest: {}", digest.to_hex()),
            None => "Preview digest: none".to_string(),
        },
    );
    push(&mut out, format!("Attempt: {}", report.attempt()));
    push(
        &mut out,
        format!("Status: {}", enum_label(&report.status())),
    );
    push(
        &mut out,
        match report.signature() {
            Some(signature) => format!("Signature: {}", signature.to_base58()),
            None => "Signature: none".to_string(),
        },
    );
    push(
        &mut out,
        match report.slot() {
            Some(slot) => format!("Slot: {}", slot.get()),
            None => "Slot: unknown".to_string(),
        },
    );
    push(
        &mut out,
        match report.confirmed_at() {
            Some(time) => format!("Confirmed at: {}", format_timestamp(time)),
            None => "Confirmed at: unknown".to_string(),
        },
    );
    push(
        &mut out,
        match report.expires_at() {
            Some(time) => format!("Expires at: {}", format_timestamp(time)),
            None => "Expires at: unknown".to_string(),
        },
    );
    push(
        &mut out,
        format!("Warnings: {}", report.warnings().join(", ")),
    );
    if report.issues().is_empty() {
        push(&mut out, "Issues: none".to_string());
    } else {
        push(&mut out, "Issues:".to_string());
        for issue in report.issues() {
            push(
                &mut out,
                format!(
                    "  {}: {} — next: {}",
                    issue.code().as_str(),
                    issue.message(),
                    issue.next_action()
                ),
            );
        }
    }
    push(
        &mut out,
        match report.next_action() {
            Some(action) => format!("Next action: {action}"),
            None => "Next action: none".to_string(),
        },
    );
    push(
        &mut out,
        match report.error_code() {
            Some(code) => format!("Error code: {}", code.as_str()),
            None => "Error code: none".to_string(),
        },
    );
    out
}

// Keep json_string referenced so table-driven consistency checks stay linked.
#[allow(dead_code)]
fn _json_string(value: &str) -> String {
    json_string(value)
}
