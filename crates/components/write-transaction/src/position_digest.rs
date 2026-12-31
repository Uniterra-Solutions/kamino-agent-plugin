//! Canonical v2 confirmation payload and digest construction.
//!
//! The payload is a deterministic, self-describing byte string:
//!
//! * every field is `u32 BE name_len || name || u64 BE value_len || value`;
//! * field order and field names are fixed by this module;
//! * integers use their fixed-width big-endian representation
//!   (`u8` = 1, `u16` = 2, `u32` = 4, `u64`/`i64` = 8 bytes, `bool` = 1 byte);
//! * addresses are their original 32 decoded bytes, never Base58 text;
//! * optional values are `[0x00]` or `[0x01] || inner_bytes`;
//! * ordered arrays are `u32 BE count || (u64 BE item_len || item_bytes)*`,
//!   where each complex item is itself a sequence of named fields;
//! * observation slots (rent source slot, snapshot slot, blockhash) are not
//!   authorization fields and are deliberately not encoded.
//!
//! This module is the single owner of the v2 confirmation domain
//! (`kamino-write-confirmation/v2`), field order, length/number encoding,
//! optional markers, nonce/time fields and digest derivation; the resulting
//! 32-byte digest is shown as lowercase 64-hex by the shared data shape.
//! `PositionPreview::build` exposes the payload only through its result shape;
//! the raw encoder stays private to this crate.

use sha2::{Digest, Sha256};
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{AccountId, ExactDecimal, MintId, Timestamp, WalletAddress};
use uniclaviger_data::write::{
    AccountMetaPlan, ConfirmationDigest, InstructionPlan, MAX_TRANSACTION_BYTES, PolicyVersion,
    WriteErrorCode,
};

const CONFIRMATION_DOMAIN: &str = "kamino-write-confirmation/v2";

fn write_value(buffer: &mut Vec<u8>, name: &str, value: &[u8]) {
    buffer.extend_from_slice(&(name.len() as u32).to_be_bytes());
    buffer.extend_from_slice(name.as_bytes());
    buffer.extend_from_slice(&(value.len() as u64).to_be_bytes());
    buffer.extend_from_slice(value);
}

fn u8_bytes(value: u8) -> [u8; 1] {
    [value]
}

fn u16_bytes(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

fn u32_bytes(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

fn u64_bytes(value: u64) -> [u8; 8] {
    value.to_be_bytes()
}

fn i64_bytes(value: i64) -> [u8; 8] {
    value.to_be_bytes()
}

fn bool_bytes(value: bool) -> [u8; 1] {
    [u8::from(value)]
}

fn option_bytes(inner: Option<Vec<u8>>) -> Vec<u8> {
    match inner {
        None => vec![0],
        Some(mut bytes) => {
            let mut out = Vec::with_capacity(bytes.len() + 1);
            out.push(1);
            out.append(&mut bytes);
            out
        }
    }
}

fn opt_u64(value: Option<u64>) -> Vec<u8> {
    option_bytes(value.map(|value| u64_bytes(value).to_vec()))
}

fn opt_u8(value: Option<u8>) -> Vec<u8> {
    option_bytes(value.map(|value| u8_bytes(value).to_vec()))
}

fn opt_bool(value: Option<bool>) -> Vec<u8> {
    option_bytes(value.map(|value| bool_bytes(value).to_vec()))
}

fn opt_string(value: Option<&str>) -> Vec<u8> {
    option_bytes(value.map(|value| value.as_bytes().to_vec()))
}

fn array_bytes(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for item in items {
        out.extend_from_slice(&(item.len() as u64).to_be_bytes());
        out.extend_from_slice(item);
    }
    out
}

fn invalid_digest_input() -> PositionError {
    PositionError::Write {
        code: WriteErrorCode::ContractViolation,
    }
}

fn address_bytes(value: &str) -> Result<[u8; 32], PositionError> {
    WalletAddress::parse(value)
        .map(|parsed| parsed.bytes())
        .map_err(|_| invalid_digest_input())
}

fn account_bytes(address: &AccountId) -> Result<[u8; 32], PositionError> {
    address_bytes(address.as_str())
}

fn mint_bytes(mint: &MintId) -> Result<[u8; 32], PositionError> {
    address_bytes(&mint.0)
}

fn action_encoding(action: PositionAction) -> (&'static str, &'static str, Option<u64>) {
    match action {
        PositionAction::Deposit(value) => ("deposit", "liquidity_base_units", Some(value.get())),
        PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => {
            ("withdraw", "collateral_base_units", Some(value.get()))
        }
        PositionAction::Withdraw(WithdrawAmount::All) => ("withdraw", "all_collateral", None),
        PositionAction::Repay(value) => ("repay", "liquidity_base_units", Some(value.get())),
        PositionAction::Borrow(value) => ("borrow", "liquidity_base_units", Some(value.get())),
    }
}

fn instruction_item(instruction: &InstructionPlan) -> Result<Vec<u8>, PositionError> {
    let mut item = Vec::new();
    write_value(&mut item, "kind", instruction.kind().as_str().as_bytes());
    write_value(
        &mut item,
        "program_id",
        &account_bytes(instruction.program_id())?,
    );
    let mut accounts = Vec::with_capacity(instruction.accounts().len());
    for account in instruction.accounts() {
        accounts.push(account_item(account)?);
    }
    write_value(&mut item, "accounts", &array_bytes(&accounts));
    write_value(&mut item, "data", instruction.data());
    Ok(item)
}

fn account_item(account: &AccountMetaPlan) -> Result<Vec<u8>, PositionError> {
    let mut item = Vec::new();
    write_value(&mut item, "address", &account_bytes(account.address())?);
    write_value(&mut item, "is_signer", &bool_bytes(account.is_signer()));
    write_value(&mut item, "is_writable", &bool_bytes(account.is_writable()));
    Ok(item)
}

fn target_view_fields(prefix: &str, view: &PositionTargetView, out: &mut Vec<u8>) {
    write_value(
        out,
        &format!("{prefix}_collateral"),
        &u64_bytes(view.collateral()),
    );
    write_value(
        out,
        &format!("{prefix}_debt"),
        view.debt().as_str().as_bytes(),
    );
    write_value(
        out,
        &format!("{prefix}_wallet_liquidity"),
        &opt_u64(view.wallet_liquidity()),
    );
}

fn quote_fields(plan: &PositionPlan, out: &mut Vec<u8>) {
    let quote = plan.quote();
    let kind = match quote {
        PositionQuote::Deposit(_) => "deposit",
        PositionQuote::Withdraw(_) => "withdraw",
        PositionQuote::Repay(_) => "repay",
        PositionQuote::Borrow(_) => "borrow",
    };
    write_value(out, "kind", kind.as_bytes());
    write_value(
        out,
        "bounds_min_liquidity",
        &u64_bytes(quote.bounds().min_liquidity()),
    );
    write_value(
        out,
        "bounds_max_liquidity",
        &u64_bytes(quote.bounds().max_liquidity()),
    );

    target_view_fields("before", quote.before(), out);
    target_view_fields("after", quote.after(), out);

    let fees = quote.fees();
    write_value(
        out,
        "network_fee_lamports",
        &opt_u64(fees.network_fee_lamports()),
    );
    write_value(out, "rent_lamports", &u64_bytes(fees.rent_lamports()));
    write_value(
        out,
        "origination_fee_liquidity",
        &u64_bytes(fees.origination_fee_liquidity()),
    );
    write_value(
        out,
        "protocol_fee_liquidity",
        &u64_bytes(fees.protocol_fee_liquidity()),
    );
    write_value(
        out,
        "referral_fee_liquidity",
        &u64_bytes(fees.referral_fee_liquidity()),
    );
    write_value(
        out,
        "repayment_penalty_liquidity",
        &u64_bytes(fees.repayment_penalty_liquidity()),
    );

    let mut deposit_requested = None;
    let mut deposit_actual = None;
    let mut deposit_minted = None;
    let mut deposit_liquidity_decimals = None;
    let mut deposit_collateral_decimals = None;
    let mut withdraw_requested_all = None;
    let mut withdraw_requested_collateral = None;
    let mut withdraw_actual_collateral = None;
    let mut withdraw_expected_liquidity = None;
    let mut withdraw_liquidity_decimals = None;
    let mut withdraw_collateral_decimals = None;
    let mut withdraw_closes = None;
    let mut repay_requested_cap = None;
    let mut repay_settled_debt = None;
    let mut repay_actual_debit = None;
    let mut repay_penalty = None;
    let mut borrow_requested_net = None;
    let mut borrow_gross = None;

    match quote {
        PositionQuote::Deposit(value) => {
            deposit_requested = Some(value.requested_liquidity());
            deposit_actual = Some(value.actual_liquidity());
            deposit_minted = Some(value.minted_collateral());
            deposit_liquidity_decimals = Some(value.liquidity_decimals());
            deposit_collateral_decimals = Some(value.collateral_decimals());
        }
        PositionQuote::Withdraw(value) => {
            withdraw_requested_all = Some(value.requested() == WithdrawAmount::All);
            if let WithdrawAmount::Collateral(amount) = value.requested() {
                withdraw_requested_collateral = Some(amount.get());
            }
            withdraw_actual_collateral = Some(value.actual_collateral());
            withdraw_expected_liquidity = Some(value.expected_liquidity());
            withdraw_liquidity_decimals = Some(value.liquidity_decimals());
            withdraw_collateral_decimals = Some(value.collateral_decimals());
            withdraw_closes = Some(value.closes_obligation());
        }
        PositionQuote::Repay(value) => {
            repay_requested_cap = Some(value.requested_cap());
            repay_settled_debt = Some(value.settled_debt().as_str().to_string());
            repay_actual_debit = Some(value.actual_debit());
            repay_penalty = Some(value.penalty_liquidity());
        }
        PositionQuote::Borrow(value) => {
            borrow_requested_net = Some(value.requested_net_liquidity());
            borrow_gross = Some(value.gross_liquidity());
        }
    }

    write_value(
        out,
        "deposit_requested_liquidity",
        &opt_u64(deposit_requested),
    );
    write_value(out, "deposit_actual_liquidity", &opt_u64(deposit_actual));
    write_value(out, "deposit_minted_collateral", &opt_u64(deposit_minted));
    write_value(
        out,
        "deposit_liquidity_decimals",
        &opt_u8(deposit_liquidity_decimals),
    );
    write_value(
        out,
        "deposit_collateral_decimals",
        &opt_u8(deposit_collateral_decimals),
    );
    write_value(
        out,
        "withdraw_requested_all",
        &opt_bool(withdraw_requested_all),
    );
    write_value(
        out,
        "withdraw_requested_collateral",
        &opt_u64(withdraw_requested_collateral),
    );
    write_value(
        out,
        "withdraw_actual_collateral",
        &opt_u64(withdraw_actual_collateral),
    );
    write_value(
        out,
        "withdraw_expected_liquidity",
        &opt_u64(withdraw_expected_liquidity),
    );
    write_value(
        out,
        "withdraw_liquidity_decimals",
        &opt_u8(withdraw_liquidity_decimals),
    );
    write_value(
        out,
        "withdraw_collateral_decimals",
        &opt_u8(withdraw_collateral_decimals),
    );
    write_value(
        out,
        "withdraw_closes_obligation",
        &opt_bool(withdraw_closes),
    );
    write_value(out, "repay_requested_cap", &opt_u64(repay_requested_cap));
    write_value(
        out,
        "repay_settled_debt",
        &opt_string(repay_settled_debt.as_deref()),
    );
    write_value(out, "repay_actual_debit", &opt_u64(repay_actual_debit));
    write_value(out, "repay_penalty_liquidity", &opt_u64(repay_penalty));
    write_value(
        out,
        "borrow_requested_net_liquidity",
        &opt_u64(borrow_requested_net),
    );
    write_value(out, "borrow_gross_liquidity", &opt_u64(borrow_gross));
}

fn ratio_reason_text(reason: Option<RiskRatioReason>) -> Option<&'static str> {
    reason.map(|reason| match reason {
        RiskRatioReason::NoDebt => "no_debt",
        RiskRatioReason::EmptyCollateral => "empty_collateral",
    })
}

fn risk_value_fields(prefix: &str, values: &PositionRiskValues, out: &mut Vec<u8>) {
    let write_name = |name: &str| format!("{prefix}_{name}");
    write_value(
        out,
        &write_name("total_deposit_value"),
        values.total_deposit_value().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("unweighted_debt"),
        values.unweighted_debt().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("weighted_debt"),
        values.weighted_debt().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("allowed_borrow_value"),
        values.allowed_borrow_value().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("liquidation_threshold"),
        values.liquidation_threshold().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("borrowable_value"),
        values.borrowable_value().as_str().as_bytes(),
    );
    write_value(
        out,
        &write_name("ltv"),
        &opt_string(values.ltv().map(ExactDecimal::as_str)),
    );
    write_value(
        out,
        &write_name("ltv_reason"),
        &opt_string(ratio_reason_text(values.ltv_reason())),
    );
    write_value(
        out,
        &write_name("raw_ltv"),
        &opt_string(values.raw_ltv().map(ExactDecimal::as_str)),
    );
    write_value(
        out,
        &write_name("health"),
        &opt_string(values.health().map(ExactDecimal::as_str)),
    );
    write_value(
        out,
        &write_name("health_reason"),
        &opt_string(ratio_reason_text(values.health_reason())),
    );
}

fn risk_fields(plan: &PositionPlan, out: &mut Vec<u8>) {
    risk_value_fields("before", plan.risk().before(), out);
    risk_value_fields("after", plan.risk().after(), out);
}

/// Fixed execution-authorization window for a v2 position confirmation.
///
/// This is the single owner of the fixed 300,000 ms TTL: it derives the
/// expiry from the issue time, validates a supplied issue/expiry pair against
/// that fixed TTL and answers validity at an observed clock instant. The
/// window is half-open: `issued_at <= now < expires_at` is valid, a backwards
/// clock (`now < issued_at`) is rejected and `now >= expires_at` is expired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PositionConfirmationWindow {
    issued_at: Timestamp,
    expires_at: Timestamp,
}

/// Why supplied issue/expiry bounds do not form a fixed-TTL window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmationWindowError {
    NegativeIssue,
    ExpiryOverflow,
    ExpiryMismatch,
}

/// Validity of an observed timestamp inside a confirmation window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmationWindowState {
    Valid,
    Expired,
    ClockRegressed,
}

impl PositionConfirmationWindow {
    pub(crate) fn ttl_millis() -> i64 {
        PREVIEW_TTL_MILLIS
    }

    pub(crate) fn expiry_for(issued_at: Timestamp) -> Option<Timestamp> {
        issued_at
            .as_millis()
            .checked_add(Self::ttl_millis())
            .map(Timestamp::from_millis)
    }

    fn issue(issued_at: Timestamp) -> Result<Self, ConfirmationWindowError> {
        if issued_at.as_millis() < 0 {
            return Err(ConfirmationWindowError::NegativeIssue);
        }
        let expires_at =
            Self::expiry_for(issued_at).ok_or(ConfirmationWindowError::ExpiryOverflow)?;
        Ok(Self {
            issued_at,
            expires_at,
        })
    }

    pub(crate) fn validate(
        issued_at: Timestamp,
        expires_at: Timestamp,
    ) -> Result<Self, ConfirmationWindowError> {
        let window = Self::issue(issued_at)?;
        if expires_at.as_millis() != window.expires_at.as_millis() {
            return Err(ConfirmationWindowError::ExpiryMismatch);
        }
        Ok(window)
    }

    pub(crate) fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    pub(crate) fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    pub(crate) fn state_at(&self, now: Timestamp) -> ConfirmationWindowState {
        if now.as_millis() < self.issued_at.as_millis() {
            ConfirmationWindowState::ClockRegressed
        } else if now.as_millis() >= self.expires_at.as_millis() {
            ConfirmationWindowState::Expired
        } else {
            ConfirmationWindowState::Valid
        }
    }
}

/// Semantic contract for a v2 confirmation binding: the frozen plan fields,
/// the confirmation purpose (domain plus action/unit), and the authorization
/// policy binding (policy version, fee/rent bounds, transaction size, preview
/// TTL, nonce and issue/expiry window) are fixed and encoded only here. The
/// field order below is the frozen wire order; callers construct previews only
/// through `PositionTask`/`PositionPreview` and never assemble a bare digest.
pub(crate) struct PositionConfirmationBinding<'a> {
    plan: &'a PositionPlan,
    nonce: &'a str,
    window: PositionConfirmationWindow,
}

impl<'a> PositionConfirmationBinding<'a> {
    pub(crate) fn new(
        plan: &'a PositionPlan,
        nonce: &'a str,
        issued_at: Timestamp,
        expires_at: Timestamp,
    ) -> Result<Self, PositionError> {
        let window = match PositionConfirmationWindow::validate(issued_at, expires_at) {
            Ok(window) => window,
            Err(ConfirmationWindowError::ExpiryMismatch) => {
                return Err(PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired,
                });
            }
            Err(
                ConfirmationWindowError::NegativeIssue | ConfirmationWindowError::ExpiryOverflow,
            ) => return Err(invalid_digest_input()),
        };
        let policy = plan.policy();
        if policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION)
            || policy.preview_ttl_millis() as i64 != PositionConfirmationWindow::ttl_millis()
            || policy.max_transaction_bytes() as usize != MAX_TRANSACTION_BYTES
        {
            return Err(invalid_digest_input());
        }
        Ok(Self {
            plan,
            nonce,
            window,
        })
    }

    pub(crate) fn canonical_payload(&self) -> Result<Vec<u8>, PositionError> {
        encode_confirmation_binding(
            self.plan,
            self.nonce,
            self.window.issued_at(),
            self.window.expires_at(),
        )
    }
}

fn encode_confirmation_binding(
    plan: &PositionPlan,
    nonce: &str,
    issued_at: Timestamp,
    expires_at: Timestamp,
) -> Result<Vec<u8>, PositionError> {
    let policy = plan.policy();
    let mut out = Vec::new();

    write_value(&mut out, "domain", CONFIRMATION_DOMAIN.as_bytes());
    write_value(
        &mut out,
        "plan_schema_version",
        plan.schema_version().as_str().as_bytes(),
    );
    write_value(
        &mut out,
        "policy_version",
        &u16_bytes(policy.policy_version().0),
    );
    write_value(
        &mut out,
        "preview_ttl_millis",
        &u32_bytes(policy.preview_ttl_millis()),
    );
    write_value(
        &mut out,
        "max_transaction_bytes",
        &u32_bytes(policy.max_transaction_bytes()),
    );
    write_value(
        &mut out,
        "fee_bound_lamports",
        &u64_bytes(policy.fee_bound().max_lamports()),
    );
    write_value(
        &mut out,
        "rent_bound_lamports",
        &u64_bytes(policy.rent_bound().max_lamports()),
    );
    write_value(&mut out, "nonce", nonce.as_bytes());
    write_value(
        &mut out,
        "issued_at_millis",
        &i64_bytes(issued_at.as_millis()),
    );
    write_value(
        &mut out,
        "expires_at_millis",
        &i64_bytes(expires_at.as_millis()),
    );
    write_value(
        &mut out,
        "scope_config_id",
        plan.scope().config_id.0.as_bytes(),
    );
    write_value(
        &mut out,
        "scope_network",
        plan.scope().network.as_str().as_bytes(),
    );
    write_value(&mut out, "wallet", &plan.wallet().bytes());
    write_value(&mut out, "payer", &plan.payer().bytes());
    write_value(&mut out, "signer", &plan.signer().bytes());
    write_value(&mut out, "market", &account_bytes(plan.market())?);
    let obligation = match plan.obligation() {
        Some(obligation) => Some(account_bytes(obligation)?.to_vec()),
        None => None,
    };
    write_value(&mut out, "obligation", &option_bytes(obligation));
    write_value(&mut out, "reserve", &account_bytes(plan.reserve())?);
    write_value(
        &mut out,
        "liquidity_mint",
        &mint_bytes(plan.liquidity_mint())?,
    );

    let (action_kind, action_unit, action_amount) = action_encoding(plan.action());
    write_value(&mut out, "action_kind", action_kind.as_bytes());
    write_value(&mut out, "action_unit", action_unit.as_bytes());
    write_value(&mut out, "action_amount", &opt_u64(action_amount));

    match plan.obligation_resolution() {
        uniclaviger_data::write::ObligationResolution::UseExisting { address } => {
            write_value(&mut out, "obligation_resolution_kind", b"use_existing");
            write_value(
                &mut out,
                "obligation_existing_address",
                &option_bytes(Some(account_bytes(address)?.to_vec())),
            );
            write_value(&mut out, "obligation_new_pda", &option_bytes(None));
            write_value(&mut out, "obligation_new_tag", &opt_u8(None));
            write_value(&mut out, "obligation_new_id", &opt_u8(None));
            write_value(&mut out, "obligation_create_user_metadata", &opt_bool(None));
        }
        uniclaviger_data::write::ObligationResolution::CreateNew {
            pda,
            tag,
            id,
            create_user_metadata,
        } => {
            write_value(&mut out, "obligation_resolution_kind", b"create_new");
            write_value(&mut out, "obligation_existing_address", &option_bytes(None));
            write_value(
                &mut out,
                "obligation_new_pda",
                &option_bytes(Some(account_bytes(pda)?.to_vec())),
            );
            write_value(&mut out, "obligation_new_tag", &opt_u8(Some(*tag)));
            write_value(&mut out, "obligation_new_id", &opt_u8(Some(*id)));
            write_value(
                &mut out,
                "obligation_create_user_metadata",
                &opt_bool(Some(*create_user_metadata)),
            );
        }
    }

    let mut instructions = Vec::with_capacity(plan.instructions().len());
    for instruction in plan.instructions() {
        instructions.push(instruction_item(instruction)?);
    }
    write_value(&mut out, "instructions", &array_bytes(&instructions));
    write_value(
        &mut out,
        "compute_unit_limit",
        &u32_bytes(plan.compute_unit_limit()),
    );
    write_value(
        &mut out,
        "requires_ata_creation",
        &bool_bytes(plan.requires_ata_creation()),
    );

    let mut rent = Vec::with_capacity(plan.rent().len());
    for estimate in plan.rent() {
        let mut item = Vec::new();
        write_value(&mut item, "lamports", &u64_bytes(estimate.lamports()));
        write_value(&mut item, "bytes", &u32_bytes(estimate.bytes()));
        rent.push(item);
    }
    write_value(&mut out, "rent", &array_bytes(&rent));
    write_value(
        &mut out,
        "total_rent_lamports",
        &u64_bytes(plan.total_rent_lamports()),
    );

    let mut quote = Vec::new();
    quote_fields(plan, &mut quote);
    write_value(&mut out, "quote", &quote);

    let mut risk = Vec::new();
    risk_fields(plan, &mut risk);
    write_value(&mut out, "risk", &risk);

    Ok(out)
}

pub(crate) fn digest_from_payload(payload: &[u8]) -> ConfirmationDigest {
    ConfirmationDigest::from_bytes(sha256_message(payload))
}

pub(crate) fn payload_matches_digest(payload: &[u8], digest: ConfirmationDigest) -> bool {
    digest_from_payload(payload) == digest
}

pub(crate) fn sha256_message(message: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(message);
    hasher.finalize().into()
}

/// Extract the liquidity mint from a valid canonical payload when no plan is
/// available (for example an original preview record that expired before
/// replanning). Returns `None` for malformed or truncated payloads.
pub(crate) fn extract_liquidity_mint(payload: &[u8]) -> Option<MintId> {
    let mut cursor = 0usize;
    while cursor < payload.len() {
        if payload.len() - cursor < 4 {
            return None;
        }
        let name_len = u32::from_be_bytes(payload[cursor..cursor + 4].try_into().ok()?) as usize;
        cursor += 4;
        if payload.len() - cursor < name_len + 8 {
            return None;
        }
        let name = &payload[cursor..cursor + name_len];
        cursor += name_len;
        let value_len = u64::from_be_bytes(payload[cursor..cursor + 8].try_into().ok()?) as usize;
        cursor += 8;
        if payload.len() - cursor < value_len {
            return None;
        }
        let value = &payload[cursor..cursor + value_len];
        cursor += value_len;
        if name == b"liquidity_mint" {
            let bytes: [u8; 32] = value.try_into().ok()?;
            return Some(MintId(WalletAddress::from_bytes(bytes).to_string()));
        }
    }
    None
}
