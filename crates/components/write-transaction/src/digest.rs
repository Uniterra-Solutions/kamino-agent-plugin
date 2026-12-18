//! Canonical confirmation-digest construction over frozen write data only.
//!
//! Every field is length-prefixed so distinct field boundaries can never
//! collide. The digest binds the obligation action, PDA, tag/id,
//! create_user_metadata decision, amount, fee/rent/quote bounds, signer public
//! key and policy version.

use kamino_agent_data::write::*;
use sha2::{Digest, Sha256};

fn feed(hasher: &mut Sha256, label: &[u8], value: &[u8]) {
    hasher.update((label.len() as u64).to_be_bytes());
    hasher.update(label);
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value);
}

fn feed_u64(hasher: &mut Sha256, label: &[u8], value: u64) {
    feed(hasher, label, &value.to_be_bytes());
}

fn feed_option_str(hasher: &mut Sha256, label: &[u8], value: Option<&str>) {
    match value {
        Some(value) => {
            feed(hasher, label, b"some");
            feed(hasher, label, value.as_bytes());
        }
        None => feed(hasher, label, b"none"),
    }
}

fn feed_resolution(hasher: &mut Sha256, resolution: &ObligationResolution) {
    match resolution {
        ObligationResolution::UseExisting { address } => {
            feed(hasher, b"obligation_action", b"use_existing");
            feed(hasher, b"existing_address", address.as_str().as_bytes());
        }
        ObligationResolution::CreateNew {
            pda,
            tag,
            id,
            create_user_metadata,
        } => {
            feed(hasher, b"obligation_action", b"create_new");
            feed(hasher, b"new_pda", pda.as_str().as_bytes());
            feed(hasher, b"tag", &[*tag]);
            feed(hasher, b"id", &[*id]);
            feed(
                hasher,
                b"create_user_metadata",
                if *create_user_metadata {
                    b"true"
                } else {
                    b"false"
                },
            );
        }
    }
}

fn feed_quote(hasher: &mut Sha256, quote: &CollateralQuote) {
    match quote {
        CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            bounds,
        } => {
            feed(hasher, b"quote", b"deposit");
            feed_u64(hasher, b"requested_liquidity", *requested_liquidity);
            feed_u64(hasher, b"actual_liquidity", *actual_liquidity);
            feed_u64(hasher, b"minted_collateral", *minted_collateral);
            feed(hasher, b"liquidity_decimals", &[*liquidity_decimals]);
            feed(hasher, b"collateral_decimals", &[*collateral_decimals]);
            feed_u64(hasher, b"quote_min", bounds.min_liquidity());
            feed_u64(hasher, b"quote_max", bounds.max_liquidity());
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
            feed(hasher, b"quote", b"withdraw");
            feed_u64(hasher, b"collateral", *collateral);
            feed_u64(hasher, b"expected_liquidity", *expected_liquidity);
            feed(hasher, b"liquidity_decimals", &[*liquidity_decimals]);
            feed(hasher, b"collateral_decimals", &[*collateral_decimals]);
            feed_u64(hasher, b"quote_min", bounds.min_liquidity());
            feed_u64(hasher, b"quote_max", bounds.max_liquidity());
            feed_option_str(
                hasher,
                b"projected_ltv",
                projected_ltv.as_ref().map(|value| value.as_str()),
            );
            feed_option_str(
                hasher,
                b"projected_health",
                projected_health.as_ref().map(|value| value.as_str()),
            );
            feed(
                hasher,
                b"closes_obligation",
                if *closes_obligation {
                    b"true"
                } else {
                    b"false"
                },
            );
        }
    }
}

/// Compute the canonical confirmation digest from a frozen intent, quote and
/// signer public key. Pure: reads data only and performs no I/O.
pub(crate) fn compute_confirmation_digest(
    intent: &WriteIntent,
    quote: &CollateralQuote,
    signer_public_key: &SignerPublicKey,
) -> ConfirmationDigest {
    let mut hasher = Sha256::new();
    feed(
        &mut hasher,
        b"digest_version",
        b"kamino-write-confirmation/v1",
    );
    feed(
        &mut hasher,
        b"operation",
        intent.operation().as_str().as_bytes(),
    );
    feed(
        &mut hasher,
        b"network",
        intent.network().as_str().as_bytes(),
    );
    feed(&mut hasher, b"wallet", intent.wallet().as_str().as_bytes());
    feed(&mut hasher, b"market", intent.market().as_str().as_bytes());
    feed(
        &mut hasher,
        b"obligation",
        intent.obligation().as_str().as_bytes(),
    );
    feed_resolution(&mut hasher, intent.obligation_resolution());
    feed(
        &mut hasher,
        b"reserve",
        intent.reserve().as_str().as_bytes(),
    );
    feed(
        &mut hasher,
        b"liquidity_mint",
        intent.liquidity_mint().0.as_bytes(),
    );
    match intent.amount() {
        AmountSpec::LiquidityBaseUnits(value) => {
            feed(&mut hasher, b"amount", b"liquidity_base_units");
            feed_u64(&mut hasher, b"amount_value", value);
        }
        AmountSpec::CollateralBaseUnits(value) => {
            feed(&mut hasher, b"amount", b"collateral_base_units");
            feed_u64(&mut hasher, b"amount_value", value);
        }
        AmountSpec::AllCollateral => {
            feed(&mut hasher, b"amount", b"all_collateral");
        }
    }
    feed_u64(&mut hasher, b"fee_bound", intent.fee_bound().max_lamports());
    feed_u64(
        &mut hasher,
        b"rent_bound",
        intent.rent_bound().max_lamports(),
    );
    feed_u64(
        &mut hasher,
        b"intent_quote_min",
        intent.quote_bounds().min_liquidity(),
    );
    feed_u64(
        &mut hasher,
        b"intent_quote_max",
        intent.quote_bounds().max_liquidity(),
    );
    feed(
        &mut hasher,
        b"policy_version",
        &intent.policy_version().0.to_be_bytes(),
    );
    feed(
        &mut hasher,
        b"confirmation_nonce",
        intent.confirmation_nonce().as_bytes(),
    );
    feed_quote(&mut hasher, quote);
    feed(
        &mut hasher,
        b"signer_public_key",
        &signer_public_key.bytes(),
    );
    ConfirmationDigest::from_bytes(hasher.finalize().into())
}
