//! Historical v1 write preview/report pure render rules.
//!
//! The public v1 preview/report projection entries were deleted; only these
//! crate-private test-only historical pure rules remain so the original text
//! and JSON vector assertions stay executable without any production render
//! path. Both rules read only shared write data shapes. Missing values stay
//! explicit (null/unknown) and never turn into numeric zero.

use serde_json::{Value, json};
use uniclaviger_data::write::*;

use super::{enum_label, format_timestamp, json_string};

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


#[cfg(test)]
mod historical_tests {
    use super::*;
    use uniclaviger_data::shapes::*;

    const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
    const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
    const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
    const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
    const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const PDA: &str = "CTWj6wfgYeqsKCEUMqzK2fu2icoPQ1iTqFTnnFXygkq8";

    fn wallet() -> WalletAddress {
        WalletAddress::parse(WALLET).unwrap()
    }

    fn intent(create: bool) -> WriteIntent {
        let resolution = if create {
            ObligationResolution::create_new_vanilla(
                AccountId::new(PDA),
                true,
            )
            .unwrap()
        } else {
            ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap()
        };
        WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            AccountId::new(MARKET),
            AccountId::new(if create { PDA } else { OBLIGATION }),
            resolution,
            AccountId::new(RESERVE),
            MintId(MINT.to_string()),
            AmountSpec::LiquidityBaseUnits(1_000_001),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
            PolicyVersion(1),
            "nonce".to_string(),
        )
        .unwrap()
    }

    fn preview(create: bool) -> Preview {
        let quote = CollateralQuote::deposit(
            1_000_001,
            1_000_000,
            333_333,
            6,
            6,
            1_000_000,
            1_000_000,
        )
        .unwrap();
        let rent = if create {
            vec![
                RentEstimate::new(1_000_000, 1_032, Slot(42)).unwrap(),
                RentEstimate::new(2_500_000, 3_344, Slot(42)).unwrap(),
            ]
        } else {
            Vec::new()
        };
        let instructions = if create {
            vec![
                InstructionKind::ComputeBudget,
                InstructionKind::InitUserMetadata,
                InstructionKind::InitObligation,
                InstructionKind::RefreshReserve,
                InstructionKind::RefreshObligation,
                InstructionKind::DepositCollateralV2,
            ]
        } else {
            vec![
                InstructionKind::ComputeBudget,
                InstructionKind::RefreshReserve,
                InstructionKind::RefreshObligation,
                InstructionKind::DepositCollateralV2,
            ]
        };
        Preview::new(
            intent(create),
            quote,
            rent,
            Some(10_000_000_000),
            instructions,
            vec![
                "IrreversibleTransaction".to_string(),
                "ObligationWillBeCreated".to_string(),
            ],
            ConfirmationDigest::from_bytes([0xab; 32]),
            SignerPublicKey::from_bytes(wallet().bytes()),
            Some(Slot(42)),
        )
        .unwrap()
    }

    fn report(created: bool) -> WriteReport {
        let quote = CollateralQuote::deposit(
            1_000_001,
            1_000_000,
            333_333,
            6,
            6,
            1_000_000,
            1_000_000,
        )
        .unwrap();
        let rent = if created {
            vec![
                RentEstimate::new(1_000_000, 1_032, Slot(42)).unwrap(),
                RentEstimate::new(2_500_000, 3_344, Slot(42)).unwrap(),
            ]
        } else {
            Vec::new()
        };
        WriteReport::new(
            WriteCommand::DepositCollateral,
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(),
            Some(SignerPublicKey::from_bytes(wallet().bytes())),
            AccountId::new(MARKET),
            Some(AccountId::new(if created { PDA } else { OBLIGATION })),
            AccountId::new(RESERVE),
            MintId(MINT.to_string()),
            6,
            6,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            Some(quote),
            if created {
                WriteObligationAction::created(
                    AccountId::new(PDA),
                    0,
                    0,
                    true,
                    3_500_000,
                )
                .unwrap()
            } else {
                WriteObligationAction::existing(AccountId::new(OBLIGATION)).unwrap()
            },
            if created {
                Some(AccountId::new(PDA))
            } else {
                None
            },
            created,
            rent,
            if created { 3_500_000 } else { 0 },
            Some(5_000),
            Some(ConfirmationDigest::from_bytes([0xab; 32])),
            1,
            WriteStatus::Confirmed,
            Some(SignatureBytes::from_bytes([7u8; 64])),
            Some(Slot(43)),
            Some(Timestamp::from_millis(1_700_000_000_000)),
            None,
            vec!["IrreversibleTransaction".to_string()],
            Vec::new(),
            Some("none".to_string()),
            None,
        )
    }

    #[test]
    fn write_preview_text_and_json_expose_existing_and_create_fields_without_zero_placeholders() {
        let existing = preview(false);
        let text = render_preview_text(&existing);
        let json = render_preview_json(&existing).to_string();
        assert!(text.contains("Obligation: existing "));
        assert!(!text.contains("will-create"));
        assert!(text.contains("Confirmation digest: abab"));
        assert!(text.contains(
            "Instructions: ComputeBudget, RefreshReserve, RefreshObligation, DepositCollateralV2"
        ));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["schemaVersion"], "tx-preview/v1");
        assert_eq!(value["obligationAction"]["kind"], "existing");
        assert_eq!(value["confirmationDigest"], "ab".repeat(32));
        assert_eq!(value["amount"]["baseUnits"], "1000001");
        assert_eq!(value["amount"]["decimal"], "1.000001");
        assert_eq!(value["walletSolBalanceLamports"], "10000000000");

        let create = preview(true);
        let text = render_preview_text(&create);
        let json = render_preview_json(&create).to_string();
        assert!(text.contains("Obligation: will-create "));
        assert!(text.contains("tag=0, id=0, create_user_metadata=true"));
        assert!(text.contains("ObligationWillBeCreated"));
        assert!(text.contains("Total rent (lamports): 3500000"));
        assert!(text.contains("InitUserMetadata"));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["obligationAction"]["kind"], "will_create");
        assert_eq!(value["obligationAction"]["pda"], PDA);
        assert_eq!(value["obligationAction"]["tag"], 0);
        assert_eq!(value["obligationAction"]["id"], 0);
        assert_eq!(value["obligationAction"]["createUserMetadata"], true);
        assert_eq!(value["totalRentLamports"], "3500000");
        assert_eq!(value["rent"].as_array().unwrap().len(), 2);
        assert_eq!(value["rent"][0]["bytes"], 1032);
        assert_eq!(value["rent"][1]["bytes"], 3344);
    }

    #[test]
    fn write_report_text_and_json_share_semantics_for_success_and_failure() {
        let success = report(true);
        let text = render_report_text(&success);
        let json = render_report_json(&success).to_string();
        assert!(text.contains("Schema version: tx-output/v1"));
        assert!(text.contains("Status: confirmed"));
        assert!(text.contains("Obligation action: created "));
        assert!(text.contains("Created user metadata: true"));
        assert!(text.contains("Total rent (lamports): 3500000"));
        assert!(!text.contains("PRIVATE KEY"));
        assert!(!text.contains("passphrase"));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["schemaVersion"], "tx-output/v1");
        assert_eq!(value["command"], "deposit-collateral");
        assert_eq!(value["status"], "confirmed");
        assert_eq!(value["obligationAction"]["kind"], "created");
        assert_eq!(value["createdObligation"], PDA);
        assert_eq!(value["createdUserMetadata"], true);
        assert_eq!(value["totalRentLamports"], "3500000");
        assert_eq!(value["feeLamports"], "5000");
        assert_eq!(value["amount"]["decimal"], "1.000001");
        assert_eq!(value["quote"]["actualLiquidityBaseUnits"], "1000000");
        assert!(value["signature"].as_str().is_some());
        assert!(value["slot"] == "43");

        // Failure report keeps fixed error code and never claims created.
        let failure = report(false);
        let failure = WriteReport::new(
            failure.command(),
            failure.operation(),
            failure.network(),
            failure.wallet().clone(),
            failure.signer_public_key().cloned(),
            failure.market().clone(),
            failure.obligation().cloned(),
            failure.reserve().clone(),
            failure.liquidity_mint().clone(),
            6,
            6,
            failure.amount(),
            None,
            WriteObligationAction::existing(AccountId::new(OBLIGATION)).unwrap(),
            None,
            false,
            Vec::new(),
            0,
            None,
            None,
            1,
            WriteStatus::SimulationFailed,
            None,
            None,
            None,
            None,
            vec!["IrreversibleTransaction".to_string()],
            vec![WriteIssue::new(
                WriteErrorCode::InsufficientLiquidity,
                "InsufficientLiquidity",
                "Resolve the reported condition and start a new preview.",
            )],
            Some("Resolve the reported condition and start a new preview.".to_string()),
            Some(WriteErrorCode::InsufficientLiquidity),
        );
        let text = render_report_text(&failure);
        let json = render_report_json(&failure).to_string();
        assert!(text.contains("Status: simulation_failed"));
        assert!(text.contains("Error code: InsufficientLiquidity"));
        assert!(text.contains("Created obligation: none"));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "simulation_failed");
        assert_eq!(value["errorCode"], "InsufficientLiquidity");
        assert_eq!(value["createdObligation"], serde_json::Value::Null);
        assert_eq!(value["quote"], serde_json::Value::Null);
        assert_eq!(value["issues"][0]["code"], "InsufficientLiquidity");
        assert!(value["signature"].is_null());
    }
}
