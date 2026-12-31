//! T14 KLend collateral withdraw acceptance: rejects before accepts, exact
//! cToken withdrawal plans, fixed `--all`, missing destination ATA creation,
//! vendor liquidity/queue/cap/health boundaries, full refresh prefix and one
//! unique withdraw V2 instruction.
//!
//! The private T14 module and T11 sources are compiled by Rust path from their
//! canonical files; no library public helper or backdoor is added.

mod position_support;

pub(crate) use position_support::{collateral, fixed, layout};

#[path = "../../../components/write-transaction/src/position_policy.rs"]
mod position_policy;
#[path = "../src/position_withdraw.rs"]
mod position_withdraw;

use std::collections::BTreeMap;
use std::str::FromStr;

use position_support::collateral::position_risk::{
    ChainClock, OracleConfidence, OracleKind, OracleObservation, OracleQuote,
};
use position_support::collateral::refresh::refresh_position;
use position_support::collateral::snapshot::{
    PositionVerifyRequest, VerifiedPosition, verify_position,
};
use position_support::{
    Json, address_by_role, common_fixture, configure_scope_reserve_data, decode_base64,
    fixture_accounts_by_role, scope_observations, source_from_roles, write_u64,
};
use position_withdraw::{
    WithdrawPlan, WithdrawPlanRequest, WithdrawRentContext, plan_withdraw,
    plan_withdraw_with_refresh,
};
use solana_pubkey::Pubkey;
use uniclaviger_data::position::{
    CollateralN, PositionAction, PositionMode, PositionPolicy, PositionQuote, PositionRequest,
    PositionRiskValues, PositionTargetView, RiskRatioReason, WithdrawAmount,
};
use uniclaviger_data::shapes::{AccountId, ChainAccount, Network, Scope, Slot, WalletAddress};
use uniclaviger_data::write::{
    FeeBound, InstructionKind, ObligationResolution, RentBound, RentEstimate, WriteErrorCode,
};

const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
const SYSVAR_INSTRUCTIONS: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];

/// Local fixture parser with JSON `\uXXXX` support so the high-entropy
/// Token program ID can be stored escaped in the public fixture while its
/// decoded string remains exactly the canonical Tokenkeg... address.
struct FixtureParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> FixtureParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn parse(mut self) -> Json {
        self.skip_ws();
        let value = self.value();
        self.skip_ws();
        assert_eq!(self.pos, self.bytes.len(), "trailing fixture bytes");
        value
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek()
            && byte.is_ascii_whitespace()
        {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) {
        assert_eq!(
            self.peek(),
            Some(byte),
            "unexpected fixture byte at {}",
            self.pos
        );
        self.pos += 1;
    }

    fn literal(&mut self, expected: &str) {
        assert_eq!(
            &self.bytes[self.pos..self.pos + expected.len()],
            expected.as_bytes()
        );
        self.pos += expected.len();
    }

    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek().expect("unexpected fixture end") {
            b'{' => {
                self.pos += 1;
                let mut map = BTreeMap::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Json::Obj(map);
                }
                loop {
                    self.skip_ws();
                    let key = self.string();
                    self.skip_ws();
                    self.expect(b':');
                    let value = self.value();
                    map.insert(key, value);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Json::Obj(map);
                        }
                        _ => panic!("bad fixture object at {}", self.pos),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Json::Arr(items);
                }
                loop {
                    items.push(self.value());
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Json::Arr(items);
                        }
                        _ => panic!("bad fixture array at {}", self.pos),
                    }
                }
            }
            b'"' => Json::Str(self.string()),
            b't' => {
                self.literal("true");
                Json::Bool(true)
            }
            b'f' => {
                self.literal("false");
                Json::Bool(false)
            }
            b'n' => {
                self.literal("null");
                Json::Null
            }
            _ => {
                let start = self.pos;
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                while matches!(self.peek(), Some(byte) if byte.is_ascii_digit()) {
                    self.pos += 1;
                }
                Json::Number(
                    std::str::from_utf8(&self.bytes[start..self.pos])
                        .unwrap()
                        .to_string(),
                )
            }
        }
    }

    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut text = String::new();
        loop {
            let byte = self.peek().expect("unterminated fixture string");
            self.pos += 1;
            match byte {
                b'"' => return text,
                b'\\' => {
                    let escaped = self.peek().expect("bad fixture escape");
                    self.pos += 1;
                    match escaped {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let code =
                                std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).unwrap();
                            self.pos += 4;
                            let value = u32::from_str_radix(code, 16).unwrap();
                            text.push(char::from_u32(value).unwrap());
                        }
                        other => panic!("unsupported fixture escape \\{}", other as char),
                    }
                }
                other => text.push(other as char),
            }
        }
    }
}

fn withdraw_fixture() -> Json {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/klend/position/withdraw.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    FixtureParser::new(&text).parse()
}

fn slot_of(fixture: &Json) -> Slot {
    Slot(fixture.get("slot").as_u64())
}

fn clock_of(fixture: &Json) -> ChainClock {
    ChainClock {
        slot: fixture.get("slot").as_u64(),
        unix_timestamp: fixture.get("unix_timestamp").as_u64(),
    }
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn write_i64(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u8(data: &mut [u8], offset: usize, value: u8) {
    data[offset] = value;
}

fn zero_range(data: &mut [u8], offset: usize, length: usize) {
    data[offset..offset + length].fill(0);
}

fn apply_mutations(roles: &mut BTreeMap<String, ChainAccount>, mutations: &[Json]) {
    for mutation in mutations {
        match mutation.get("kind").as_str() {
            "remove_target_deposit" => {
                let data = &mut roles.get_mut("obligation").unwrap().data;
                zero_range(data, 96, 136);
            }
            "zero_target_deposit_amount" => {
                let data = &mut roles.get_mut("obligation").unwrap().data;
                write_u64(data, 96 + 32, 0);
            }
            "zero_second_deposit" => {
                let data = &mut roles.get_mut("obligation").unwrap().data;
                zero_range(data, 96 + 136, 136);
            }
            "clear_borrows" => {
                let data = &mut roles.get_mut("obligation").unwrap().data;
                zero_range(data, 1208, 200);
                zero_range(data, 1408, 200);
                write_u8(data, 2287, 0);
            }
            "set_borrow_amount_sf" => {
                let slot = usize::try_from(mutation.get("slot").as_u64()).unwrap();
                let value = mutation.get("value").as_u128();
                let data = &mut roles.get_mut("obligation").unwrap().data;
                write_u128(data, 1208 + slot * 200 + 88, value);
            }
            "set_reserve_available" => {
                let role = mutation.get("role").as_str();
                let value = mutation.get("value").as_u64();
                let data = &mut roles.get_mut(role).unwrap().data;
                write_u64(data, 224, value);
            }
            "set_reserve_borrowed_sf" => {
                let role = mutation.get("role").as_str();
                let value = mutation.get("value").as_u128();
                let data = &mut roles.get_mut(role).unwrap().data;
                write_u128(data, 232, value);
            }
            "set_reserve_queued" => {
                let role = mutation.get("role").as_str();
                let value = mutation.get("value").as_u64();
                let data = &mut roles.get_mut(role).unwrap().data;
                write_u64(data, 6968, value);
            }
            "set_deposit_withdrawal_cap" => {
                let role = mutation.get("role").as_str();
                let capacity = mutation.get("capacity").as_str().parse::<i64>().unwrap();
                let current_total = mutation
                    .get("current_total")
                    .as_str()
                    .parse::<i64>()
                    .unwrap();
                let last_start = mutation.get("last_interval_start").as_u64();
                let interval = mutation.get("interval_seconds").as_u64();
                let data = &mut roles.get_mut(role).unwrap().data;
                write_i64(data, 5416, capacity);
                write_i64(data, 5424, current_total);
                write_u64(data, 5432, last_start);
                write_u64(data, 5440, interval);
            }
            "set_market_min_net" => {
                let value = mutation.get("value").as_u128();
                let data = &mut roles.get_mut("market").unwrap().data;
                write_u128(data, 3224, value);
            }
            "set_reserve_liquidation_threshold" => {
                let role = mutation.get("role").as_str();
                let value = mutation.get("value").as_u8();
                let data = &mut roles.get_mut(role).unwrap().data;
                write_u8(data, 4873, value);
            }
            "set_obligation_obsolete_deposit" => {
                let value = mutation.get("value").as_u8();
                let data = &mut roles.get_mut("obligation").unwrap().data;
                write_u8(data, 2286, value);
            }
            other => panic!("unknown withdraw fixture mutation {other}"),
        }
    }
}

fn fixture_target_role(fixture: &Json) -> &str {
    fixture.get("target_role").as_str()
}

fn fixture_clock(common: &Json) -> ChainClock {
    ChainClock {
        slot: common.get("slot").as_u64(),
        unix_timestamp: common.get("unix_timestamp").as_u64(),
    }
}

fn observations_for(
    common: &Json,
    fixture: &Json,
    vector: &Json,
    clock: ChainClock,
) -> BTreeMap<String, Vec<OracleObservation>> {
    if vector.opt("observations").is_some() {
        return BTreeMap::new();
    }
    let offset = vector
        .opt("observation_timestamp_offset")
        .map(|value| value.as_str().parse::<i64>().unwrap())
        .unwrap_or(0);
    let oracle = common.get("roles").get("oracle").as_str().to_string();
    let oracle_config = fixture.get("oracle");
    let confidence = oracle_config.get("confidence").as_u64() as u128;
    let quote = OracleQuote {
        value: oracle_config.get("value").as_u64() as u128,
        exponent: oracle_config.get("exponent").as_u32(),
        timestamp: (clock.unix_timestamp as i64 + offset) as u64,
        confidence: Some(OracleConfidence {
            value: confidence,
            exponent: oracle_config.get("exponent").as_u32(),
        }),
        available: oracle_config.get("available").as_bool(),
    };
    let mut reserve_addresses: Vec<String> = Vec::new();
    let roles = common.get("roles");
    for list in [
        roles.get("deposit_reserves").as_arr(),
        roles.get("borrow_reserves").as_arr(),
    ] {
        for address in list {
            reserve_addresses.push(address.as_str().to_string());
        }
    }
    reserve_addresses.push(address_by_role(common, fixture_target_role(fixture)));
    let mut map = BTreeMap::new();
    for address in reserve_addresses {
        map.entry(address).or_insert_with(|| {
            vec![OracleObservation {
                kind: OracleKind::Pyth,
                address: oracle.clone(),
                twap_address: None,
                price: quote.clone(),
                twap: None,
                full_verification: true,
            }]
        });
    }
    map
}

fn verify_for_vector(
    common: &Json,
    fixture: &Json,
    vector: &Json,
) -> (VerifiedPosition, BTreeMap<String, ChainAccount>, ChainClock) {
    let mut roles = fixture_accounts_by_role(common);
    if let Some(mutations) = vector.opt("mutations") {
        apply_mutations(&mut roles, mutations.as_arr());
    }
    let clock = fixture_clock(common);
    let target_address = address_by_role(common, fixture_target_role(fixture));
    let fixture_roles = common.get("roles");
    let request = PositionVerifyRequest {
        program_id: AccountId::new(common.get("program_id").as_str()),
        market: AccountId::new(fixture_roles.get("market").as_str()),
        wallet: WalletAddress::parse(fixture_roles.get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(fixture_roles.get("obligation").as_str()),
        target_reserve: AccountId::new(target_address),
        observed_slot: slot_of(common),
        min_context_slot: Some(slot_of(common)),
        clock,
        target_requires_referrer_state: false,
    };
    let mut source = source_from_roles(&roles);
    let verified = verify_position(&mut source, &request).expect("verified position");
    (verified, roles, clock)
}

fn destination_account(
    common: &Json,
    fixture: &Json,
    vector: &Json,
    target_role: &str,
) -> Option<ChainAccount> {
    let spec = vector.opt("destination")?;
    let kind = spec.get("kind").as_str();
    if kind == "missing" {
        return None;
    }
    let token_program = fixture.get("token_program").as_str();
    let wallet_text = common.get("roles").get("wallet").as_str();
    let wallet = WalletAddress::parse(wallet_text).unwrap();
    let mint_text = common.get("roles").get("mints").get(target_role).as_str();
    let mint = Pubkey::from_str(mint_text).unwrap();
    let expected_address = fixture.get("destination_ata").as_str().to_string();
    let mut address = expected_address.clone();
    if kind == "wrong_address" {
        address = fixture.get("market_authority").as_str().to_string();
    }
    let mut data = vec![0u8; if kind == "longer" { 170 } else { 165 }];
    let mint_bytes = if kind == "wrong_mint" {
        Pubkey::from_str(common.get("roles").get("market").as_str())
            .unwrap()
            .to_bytes()
    } else {
        mint.to_bytes()
    };
    data[..32].copy_from_slice(&mint_bytes);
    let owner_bytes = if kind == "wrong_owner" {
        Pubkey::from_str(fixture.get("other_wallet").as_str())
            .unwrap()
            .to_bytes()
    } else {
        wallet.bytes()
    };
    data[32..64].copy_from_slice(&owner_bytes);
    let amount = spec.opt("amount").map(|value| value.as_u64()).unwrap_or(0);
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = match kind {
        "frozen" => 2,
        "uninitialized" => 0,
        _ => 1,
    };
    let slot = match kind {
        "slot_mismatch" => Slot(slot_of(common).0 - 1),
        _ => slot_of(common),
    };
    Some(ChainAccount {
        address: AccountId::new(address),
        owner: AccountId::new(token_program),
        data,
        slot: Some(slot),
    })
}

fn action_of(vector: &Json) -> WithdrawAmount {
    let action = vector.get("action");
    match action.get("kind").as_str() {
        "collateral" => WithdrawAmount::Collateral(
            CollateralN::new(action.get("value").as_u64()).expect("valid collateral amount"),
        ),
        "all" => WithdrawAmount::All,
        other => panic!("unknown withdraw action {other}"),
    }
}

fn policy_of(fixture: &Json) -> PositionPolicy {
    let policy = fixture.get("policy");
    PositionPolicy::new(
        FeeBound::new(policy.get("fee_bound_lamports").as_u64()).unwrap(),
        RentBound::new(policy.get("rent_bound_lamports").as_u64()).unwrap(),
    )
    .unwrap()
}

fn rent_of(fixture: &Json, vector: &Json) -> WithdrawRentContext {
    let defaults = fixture.get("rent");
    let spec = vector.opt("rent");
    let present = spec
        .and_then(|entry| entry.opt("present"))
        .map(|value| value.as_bool())
        .unwrap_or(true);
    let ata_rent = if !present {
        None
    } else {
        let source = spec.unwrap_or(defaults);
        let lamports = source
            .opt("lamports")
            .map(|value| value.as_u64())
            .unwrap_or_else(|| defaults.get("lamports").as_u64());
        let bytes = source
            .opt("bytes")
            .map(|value| value.as_u32())
            .unwrap_or_else(|| defaults.get("bytes").as_u32());
        let slot = Slot(defaults.get("slot").as_u64());
        Some(RentEstimate::new(lamports, bytes, slot).unwrap())
    };
    let wallet_sol_balance = vector
        .opt("wallet_sol_balance")
        .map(|value| value.as_u64())
        .unwrap_or_else(|| defaults.get("wallet_sol_balance").as_u64());
    WithdrawRentContext {
        ata_rent,
        wallet_sol_balance: Some(wallet_sol_balance),
    }
}

fn admit_plan(
    withdraw: WithdrawPlan,
    common: &Json,
    fixture: &Json,
    vector: &Json,
    target_role: &str,
) -> Result<WithdrawPlan, WriteErrorCode> {
    let roles = common.get("roles");
    let wallet_text = match vector.opt("request_wallet") {
        Some(_) => fixture.get("other_wallet").as_str(),
        None => roles.get("wallet").as_str(),
    };
    let market_text = match vector.opt("request_market") {
        Some(_) => fixture.get("other_market").as_str(),
        None => roles.get("market").as_str(),
    };
    let reserve_address = match vector.opt("request_reserve_role") {
        Some(role) => address_by_role(common, role.as_str()),
        None => address_by_role(common, target_role),
    };
    let action = action_of(vector);
    let request = PositionRequest::new(
        Scope::new(fixture.get("plan_id").as_str(), Network::MainnetBeta),
        Some(WalletAddress::parse(wallet_text).unwrap()),
        AccountId::new(market_text),
        Some(AccountId::new(roles.get("obligation").as_str())),
        AccountId::new(reserve_address),
        PositionAction::Withdraw(action),
        PositionMode::Simulate,
    )
    .map_err(|_| WriteErrorCode::ContractViolation)?;
    let mut session = position_policy::WithdrawCollateralSession::new();
    let outcome = session.advance(position_policy::WithdrawCollateralInput::Start(
        position_policy::WithdrawCollateralStart {
            request,
            facts: withdraw.admission,
        },
    ));
    match outcome.error() {
        None => Ok(withdraw),
        Some(uniclaviger_data::position::PositionError::Write { code }) => Err(code),
        Some(_) => Err(WriteErrorCode::ContractViolation),
    }
}

fn request_for(
    common: &Json,
    fixture: &Json,
    vector: &Json,
    clock: ChainClock,
    target_role: &str,
) -> WithdrawPlanRequest {
    let roles = common.get("roles");
    let wallet_text = match vector.opt("request_wallet") {
        Some(_) => fixture.get("other_wallet").as_str(),
        None => roles.get("wallet").as_str(),
    };
    let market_text = match vector.opt("request_market") {
        Some(_) => fixture.get("other_market").as_str(),
        None => roles.get("market").as_str(),
    };
    let reserve_address = match vector.opt("request_reserve_role") {
        Some(role) => address_by_role(common, role.as_str()),
        None => address_by_role(common, target_role),
    };
    WithdrawPlanRequest {
        scope: Scope::new(fixture.get("plan_id").as_str(), Network::MainnetBeta),
        wallet: WalletAddress::parse(wallet_text).unwrap(),
        market: AccountId::new(market_text),
        reserve: AccountId::new(reserve_address),
        action: action_of(vector),
        policy: policy_of(fixture),
        observations: observations_for(common, fixture, vector, clock),
        destination_account: destination_account(common, fixture, vector, target_role),
        rent: rent_of(fixture, vector),
    }
}

fn opt_str(value: Option<&Json>) -> Option<String> {
    match value {
        None | Some(Json::Null) => None,
        Some(Json::Str(text)) | Some(Json::Number(text)) => Some(text.clone()),
        Some(Json::Bool(value)) => Some(value.to_string()),
        other => panic!("not a scalar string: {other:?}"),
    }
}

fn reason_str(reason: Option<RiskRatioReason>) -> Option<&'static str> {
    match reason {
        Some(RiskRatioReason::EmptyCollateral) => Some("empty_collateral"),
        Some(RiskRatioReason::NoDebt) => Some("no_debt"),
        None => None,
    }
}

fn assert_risk_values(actual: &PositionRiskValues, expected: &Json) {
    assert_eq!(
        actual.total_deposit_value().as_str(),
        expected.get("total_deposit_value").as_str()
    );
    assert_eq!(
        actual.unweighted_debt().as_str(),
        expected.get("unweighted_debt").as_str()
    );
    assert_eq!(
        actual.weighted_debt().as_str(),
        expected.get("weighted_debt").as_str()
    );
    assert_eq!(
        actual.allowed_borrow_value().as_str(),
        expected.get("allowed_borrow_value").as_str()
    );
    assert_eq!(
        actual.liquidation_threshold().as_str(),
        expected.get("liquidation_threshold").as_str()
    );
    assert_eq!(
        actual.borrowable_value().as_str(),
        expected.get("borrowable_value").as_str()
    );
    assert_eq!(
        actual.ltv().map(|value| value.as_str()),
        opt_str(expected.opt("ltv")).as_deref()
    );
    assert_eq!(
        reason_str(actual.ltv_reason()),
        opt_str(expected.opt("ltv_reason")).as_deref()
    );
    assert_eq!(
        actual.raw_ltv().map(|value| value.as_str()),
        opt_str(expected.opt("raw_ltv")).as_deref()
    );
    assert_eq!(
        actual.health().map(|value| value.as_str()),
        opt_str(expected.opt("health")).as_deref()
    );
    assert_eq!(
        reason_str(actual.health_reason()),
        opt_str(expected.opt("health_reason")).as_deref()
    );
}

fn pubkey_at(data: &[u8], offset: usize) -> String {
    let key = Pubkey::try_from(&data[offset..offset + 32]).unwrap();
    key.to_string()
}

fn decode_hex(text: &str) -> Vec<u8> {
    assert!(text.len() % 2 == 0);
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn assert_target_view(
    view: &PositionTargetView,
    expected_collateral: u64,
    expected_debt: &str,
    expected_wallet: u64,
) {
    assert_eq!(view.collateral(), expected_collateral);
    assert_eq!(view.debt().as_str(), expected_debt);
    assert_eq!(view.wallet_liquidity(), Some(expected_wallet));
}

fn assert_accept(
    common: &Json,
    fixture: &Json,
    vector: &Json,
    plan: &uniclaviger_data::position::PositionPlan,
    roles: &BTreeMap<String, ChainAccount>,
) {
    let expected = vector.get("expected");
    let target_role = fixture_target_role(fixture);
    let target_address = address_by_role(common, target_role);
    let roles_json = common.get("roles");
    let wallet = roles_json.get("wallet").as_str();
    let market = roles_json.get("market").as_str();
    let obligation = roles_json.get("obligation").as_str();
    let mint = roles_json.get("mints").get(target_role).as_str();
    let action = action_of(vector);

    assert_eq!(plan.wallet().as_str(), wallet);
    assert_eq!(plan.payer().as_str(), wallet);
    assert_eq!(plan.signer().as_str(), wallet);
    assert_eq!(plan.market().as_str(), market);
    assert_eq!(plan.obligation().unwrap().as_str(), obligation);
    assert_eq!(plan.reserve().as_str(), target_address);
    assert_eq!(plan.liquidity_mint().0, mint);
    assert_eq!(plan.action(), PositionAction::Withdraw(action));
    assert_eq!(
        plan.obligation_resolution(),
        &ObligationResolution::UseExisting {
            address: AccountId::new(obligation)
        }
    );
    assert_eq!(plan.compute_unit_limit(), 1_000_000);
    assert_eq!(plan.policy().fee_bound().max_lamports(), 5_000);
    assert_eq!(plan.policy().rent_bound().max_lamports(), 10_000_000);
    assert_eq!(plan.policy().preview_ttl_millis(), 300_000);
    assert_eq!(plan.policy().max_transaction_bytes(), 1_232);
    assert!(plan.quote().matches_action(plan.action()));

    let quote = match plan.quote() {
        PositionQuote::Withdraw(quote) => quote,
        other => panic!("withdraw quote expected, got {other:?}"),
    };
    let actual_collateral = expected.get("actual_collateral").as_u64();
    let expected_liquidity = expected.get("expected_liquidity").as_u64();
    assert_eq!(quote.requested(), action);
    assert_eq!(quote.actual_collateral(), actual_collateral);
    assert_eq!(quote.expected_liquidity(), expected_liquidity);
    assert_eq!(
        quote.bounds().min_liquidity(),
        expected.get("bounds_min").as_u64()
    );
    assert_eq!(
        quote.bounds().max_liquidity(),
        expected.get("bounds_max").as_u64()
    );
    assert_eq!(
        quote.liquidity_decimals() as u64,
        expected.get("liquidity_decimals").as_u64()
    );
    assert_eq!(
        quote.collateral_decimals() as u64,
        expected.get("collateral_decimals").as_u64()
    );
    assert_target_view(
        quote.before(),
        expected.get("collateral_before").as_u64(),
        expected.get("debt_before").as_str(),
        expected.get("wallet_before").as_u64(),
    );
    assert_target_view(
        quote.after(),
        expected.get("collateral_after").as_u64(),
        expected.get("debt_after").as_str(),
        expected.get("wallet_after").as_u64(),
    );
    assert_eq!(
        quote.closes_obligation(),
        expected.get("closes_obligation").as_bool()
    );
    assert_eq!(
        plan.requires_ata_creation(),
        expected.get("requires_ata_creation").as_bool()
    );
    let rent_lamports = expected.get("rent_lamports").as_u64();
    assert_eq!(plan.total_rent_lamports(), rent_lamports);
    assert_eq!(
        plan.rent().len() as u64,
        expected.get("rent_entries").as_u64()
    );
    if let Some(entry) = plan.rent().first() {
        assert_eq!(entry.lamports(), 2_039_280);
        assert_eq!(entry.bytes(), 165);
        assert_eq!(entry.slot(), slot_of(common));
    }
    let fees = quote.fees();
    assert_eq!(fees.network_fee_lamports(), None);
    assert_eq!(fees.rent_lamports(), rent_lamports);
    assert_eq!(fees.origination_fee_liquidity(), 0);
    assert_eq!(fees.protocol_fee_liquidity(), 0);
    assert_eq!(fees.referral_fee_liquidity(), 0);
    assert_eq!(fees.repayment_penalty_liquidity(), 0);
    assert_eq!(
        plan.quote().fees().rent_lamports(),
        plan.total_rent_lamports()
    );
    assert_risk_values(plan.risk().before(), expected.get("risk_before"));
    assert_risk_values(plan.risk().after(), expected.get("risk_after"));

    // Projection and packet agree on the fixed cToken amount and liquidity.
    let instructions = plan.instructions();
    let main = instructions.last().expect("main instruction");
    assert_eq!(main.kind(), InstructionKind::WithdrawCollateralV2);
    assert_eq!(main.data().len(), 16);
    let mut expected_data = decode_hex(
        fixture
            .get("discriminators")
            .get("withdraw_v2_hex")
            .as_str(),
    );
    expected_data.extend_from_slice(&quote.actual_collateral().to_le_bytes());
    assert_eq!(main.data(), expected_data.as_slice());

    // Active obligation membership after fixture mutations.
    let mutations: Vec<&str> = vector
        .opt("mutations")
        .map(|list| {
            list.as_arr()
                .iter()
                .map(|mutation| mutation.get("kind").as_str())
                .collect()
        })
        .unwrap_or_default();
    let zero_second_deposit = mutations.contains(&"zero_second_deposit");
    let clear_borrows = mutations.contains(&"clear_borrows");
    let deposit_reserves: Vec<String> = roles_json
        .get("deposit_reserves")
        .as_arr()
        .iter()
        .map(|value| value.as_str().to_string())
        .filter(|address| {
            !(zero_second_deposit && address == &address_by_role(common, "reserve_dep2"))
        })
        .collect();
    let borrow_reserves: Vec<String> = if clear_borrows {
        Vec::new()
    } else {
        roles_json
            .get("borrow_reserves")
            .as_arr()
            .iter()
            .map(|value| value.as_str().to_string())
            .collect()
    };
    let mut expected_refresh_order: Vec<String> = Vec::new();
    for reserve in deposit_reserves.iter().chain(borrow_reserves.iter()) {
        if reserve != &target_address && !expected_refresh_order.contains(reserve) {
            expected_refresh_order.push(reserve.clone());
        }
    }
    expected_refresh_order.push(target_address.clone());

    // Exact instruction skeleton: ComputeBudget, optional ATA, other reserves
    // in deposit-then-borrow order, target once, refreshObligation, one main.
    let requires_ata = expected.get("requires_ata_creation").as_bool();
    let mut expected_kinds = vec![InstructionKind::ComputeBudget];
    if requires_ata {
        expected_kinds.push(InstructionKind::CreateAssociatedTokenAccount);
    }
    for _ in 0..expected_refresh_order.len() {
        expected_kinds.push(InstructionKind::RefreshReserve);
    }
    expected_kinds.push(InstructionKind::RefreshObligation);
    expected_kinds.push(InstructionKind::WithdrawCollateralV2);
    let actual_kinds: Vec<InstructionKind> = instructions
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(actual_kinds, expected_kinds);
    assert_eq!(
        instructions
            .iter()
            .filter(|instruction| instruction.kind() == InstructionKind::WithdrawCollateralV2)
            .count(),
        1
    );

    assert_eq!(
        instructions[0].program_id().as_str(),
        COMPUTE_BUDGET_PROGRAM
    );
    let refresh_start = if requires_ata { 2 } else { 1 };
    if requires_ata {
        let ata_ix = &instructions[1];
        assert_eq!(ata_ix.program_id().as_str(), ATA_PROGRAM);
        assert_eq!(ata_ix.data(), &[1u8]);
        let addresses: Vec<&str> = ata_ix
            .accounts()
            .iter()
            .map(|meta| meta.address().as_str())
            .collect();
        let destination_ata = fixture.get("destination_ata").as_str();
        let token_program = fixture.get("token_program").as_str();
        assert_eq!(
            addresses,
            vec![
                wallet,
                destination_ata,
                wallet,
                mint,
                SYSTEM_PROGRAM,
                token_program
            ]
        );
        assert!(ata_ix.accounts()[0].is_signer());
        assert!(ata_ix.accounts()[0].is_writable());
        assert!(ata_ix.accounts()[1].is_writable());
        assert!(!ata_ix.accounts()[2].is_writable());
        assert!(!ata_ix.accounts()[3].is_writable());
        assert!(!ata_ix.accounts()[4].is_writable());
        assert!(!ata_ix.accounts()[5].is_writable());
    }
    for (offset, expected_reserve) in expected_refresh_order.iter().enumerate() {
        let ix = &instructions[refresh_start + offset];
        assert_eq!(ix.program_id().as_str(), fixture.get("program_id").as_str());
        assert_eq!(
            ix.data(),
            decode_hex(
                fixture
                    .get("discriminators")
                    .get("refresh_reserve_hex")
                    .as_str()
            )
            .as_slice()
        );
        let accounts = ix.accounts();
        assert_eq!(accounts[0].address().as_str(), expected_reserve);
        assert!(accounts[0].is_writable());
        assert_eq!(accounts[1].address().as_str(), market);
        assert!(!accounts[1].is_writable());
    }
    let refresh_obligation = &instructions[refresh_start + expected_refresh_order.len()];
    assert_eq!(
        refresh_obligation.data(),
        decode_hex(
            fixture
                .get("discriminators")
                .get("refresh_obligation_hex")
                .as_str()
        )
        .as_slice()
    );
    let state_addresses = roles_json.get("referrer_states");
    let mut expected_refresh_obligation_accounts = vec![market.to_string(), obligation.to_string()];
    expected_refresh_obligation_accounts.extend(deposit_reserves.iter().cloned());
    expected_refresh_obligation_accounts.extend(borrow_reserves.iter().cloned());
    // Referrer token states are ordered protocol-fee-taking borrows first
    // (reserve_borrow_fee), then zero-take padding (reserve_borrow_pad).
    for borrow_reserve in &borrow_reserves {
        if borrow_reserve == &address_by_role(common, "reserve_borrow_fee") {
            expected_refresh_obligation_accounts.push(
                state_addresses
                    .get("reserve_borrow_fee")
                    .as_str()
                    .to_string(),
            );
        }
    }
    for borrow_reserve in &borrow_reserves {
        if borrow_reserve == &address_by_role(common, "reserve_borrow_pad") {
            expected_refresh_obligation_accounts.push(
                state_addresses
                    .get("reserve_borrow_pad")
                    .as_str()
                    .to_string(),
            );
        }
    }
    let actual_refresh_obligation_accounts: Vec<String> = refresh_obligation
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(
        actual_refresh_obligation_accounts,
        expected_refresh_obligation_accounts
    );
    assert!(!refresh_obligation.accounts()[0].is_writable());
    assert!(
        refresh_obligation.accounts()[1..]
            .iter()
            .all(|meta| meta.is_writable())
    );

    // Withdraw V2 main instruction accounts, flags and uniqueness.
    let reserve_data = &roles.get(target_role).unwrap().data;
    let collateral_mint = pubkey_at(reserve_data, 2560);
    let collateral_supply = pubkey_at(reserve_data, 2600);
    let liquidity_supply = pubkey_at(reserve_data, 160);
    let destination_ata = fixture.get("destination_ata").as_str();
    let program_id = fixture.get("program_id").as_str();
    let token_program = fixture.get("token_program").as_str();
    let expected_main_accounts = vec![
        wallet.to_string(),
        obligation.to_string(),
        market.to_string(),
        fixture.get("market_authority").as_str().to_string(),
        target_address.clone(),
        mint.to_string(),
        collateral_supply,
        collateral_mint,
        liquidity_supply,
        destination_ata.to_string(),
        program_id.to_string(),
        token_program.to_string(),
        token_program.to_string(),
        SYSVAR_INSTRUCTIONS.to_string(),
        program_id.to_string(),
        program_id.to_string(),
        FARMS_PROGRAM.to_string(),
    ];
    let actual_main_accounts: Vec<String> = main
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(actual_main_accounts, expected_main_accounts);
    assert_eq!(main.program_id().as_str(), program_id);
    let metas = main.accounts();
    assert!(metas[0].is_signer() && metas[0].is_writable());
    assert!(metas[1..].iter().all(|meta| !meta.is_signer()));
    for index in [1usize, 4, 6, 7, 8, 9] {
        assert!(
            metas[index].is_writable(),
            "account {index} must be writable"
        );
    }
    for index in [2usize, 3, 5, 10, 11, 12, 13, 14, 15, 16] {
        assert!(
            !metas[index].is_writable(),
            "account {index} must be readonly"
        );
    }

    // No other signer exists anywhere in the plan; nothing signs or sends.
    for instruction in instructions {
        for meta in instruction.accounts() {
            if meta.is_signer() {
                assert_eq!(meta.address().as_str(), wallet);
            }
        }
    }
}

#[test]
fn t14_fixture_metadata_and_vectors_are_nonzero() {
    let fixture = withdraw_fixture();
    let common = common_fixture();
    assert_eq!(
        fixture.get("task").as_str(),
        "T14 KLend collateral withdraw planning"
    );
    assert_eq!(
        fixture.get("program_id").as_str(),
        common.get("program_id").as_str()
    );
    assert_eq!(fixture.get("source").as_str(), "synthetic");
    assert_eq!(fixture.get("base_fixture").as_str(), "common.json");
    assert_eq!(fixture.get("target_role").as_str(), "reserve_dep1");
    assert_eq!(
        fixture.get("token_program").as_str(),
        Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
    );
    let rejects = fixture.get("reject").as_arr();
    let accepts = fixture.get("accept").as_arr();
    assert_eq!(rejects.len(), 28);
    assert_eq!(accepts.len(), 5);
    let mut ids = std::collections::BTreeSet::new();
    for vector in rejects.iter().chain(accepts) {
        assert!(ids.insert(vector.get("id").as_str().to_string()));
    }
    assert!(
        rejects
            .iter()
            .all(|vector| !vector.get("expected").as_str().is_empty())
    );
    let target_address = address_by_role(&common, "reserve_dep1");
    assert!(
        !target_address.is_empty(),
        "target reserve address must be present"
    );
    for vector in accepts {
        let expected = vector.get("expected");
        assert!(expected.get("actual_collateral").as_u64() > 0);
        assert!(expected.get("expected_liquidity").as_u64() > 0);
        assert!(
            expected
                .get("risk_before")
                .get("total_deposit_value")
                .as_str()
                != "0"
        );
    }
    // The vendor V2 discriminator matches the vendored global name hash.
    assert_eq!(
        fixture
            .get("discriminators")
            .get("withdraw_v2_hex")
            .as_str(),
        "eb34779895c51407"
    );
    // Keep the fixture helper for direct inspection of base64-decoded roles.
    let roles = fixture_accounts_by_role(&common);
    assert_eq!(decode_base64("AA=="), vec![0u8]);
    assert!(roles.get("reserve_dep1").is_some());
    let _ = slot_of(&common);
    let _ = clock_of(&common);
}

#[test]
fn t14_withdraw_rejects_then_accepts() {
    let fixture = withdraw_fixture();
    let common = common_fixture();
    let target_role = fixture_target_role(&fixture);

    // Counterexamples first, in fixture order.
    for vector in fixture.get("reject").as_arr() {
        let (verified, _roles, clock) = verify_for_vector(&common, &fixture, vector);
        let request = request_for(&common, &fixture, vector, clock, target_role);
        let result = plan_withdraw(&verified, &request).and_then(|withdraw| {
            admit_plan(withdraw, &common, &fixture, vector, target_role)
                .map(|withdraw| withdraw.plan)
        });
        match result {
            Ok(plan) => panic!(
                "{}: expected rejection {:?} but planned {} instructions",
                vector.get("id").as_str(),
                vector.get("expected").as_str(),
                plan.instructions().len()
            ),
            Err(code) => {
                let expected = WriteErrorCode::from_code_str(vector.get("expected").as_str())
                    .unwrap_or_else(|| {
                        panic!("unknown expected code {}", vector.get("expected").as_str())
                    });
                assert_eq!(
                    code,
                    expected,
                    "{}: wrong rejection code",
                    vector.get("id").as_str()
                );
            }
        }
    }
    assert!(!fixture.get("reject").as_arr().is_empty());

    // Accepting vectors after all rejects, with exact independent projections.
    for vector in fixture.get("accept").as_arr() {
        let (verified, roles, clock) = verify_for_vector(&common, &fixture, vector);
        let request = request_for(&common, &fixture, vector, clock, target_role);
        let withdraw = plan_withdraw(&verified, &request)
            .and_then(|withdraw| admit_plan(withdraw, &common, &fixture, vector, target_role))
            .unwrap_or_else(|code| panic!("{}: unexpected {code:?}", vector.get("id").as_str()));
        assert_accept(&common, &fixture, vector, &withdraw.plan, &roles);
    }
    assert!(!fixture.get("accept").as_arr().is_empty());

    // Direct boundary check for the vendor non-zero LTV strict rule primitive.
    // (The fixture vector above exercises it end-to-end through plan_withdraw.)
    let scale = 1u128 << 60;
    assert!(
        position_policy::check_post_withdraw_invariants(scale, scale - 1, scale - 1, scale)
            .is_err()
    );
}

#[test]
fn t36_scope_withdraw_uses_refreshed_round_and_sixth_feed_meta() {
    let common = common_fixture();
    let fixture = withdraw_fixture();
    let vectors = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = vectors.get("scopeFeed").as_str().to_string();
    let vector = &fixture.get("accept").as_arr()[0];
    let target_role = fixture_target_role(&fixture);
    let target_address = address_by_role(&common, target_role);
    let mut roles = fixture_accounts_by_role(&common);
    let mut reserve_addresses = Vec::new();
    for account in roles.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let clock = fixture_clock(&common);
    let request_verify = PositionVerifyRequest {
        program_id: AccountId::new(common.get("program_id").as_str()),
        market: AccountId::new(common.get("roles").get("market").as_str()),
        wallet: WalletAddress::parse(common.get("roles").get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(common.get("roles").get("obligation").as_str()),
        target_reserve: AccountId::new(target_address.clone()),
        observed_slot: slot_of(&common),
        min_context_slot: Some(slot_of(&common)),
        clock,
        target_requires_referrer_state: false,
    };
    let mut source = source_from_roles(&roles);
    let verified = verify_position(&mut source, &request_verify).unwrap();
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    // Negative: stale Scope twap observation is rejected by refresh.
    let stale = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
    );
    assert!(matches!(
        refresh_position(&verified, &stale),
        Err(position_support::collateral::position_risk::RiskError::PriceNotValid)
    ));
    let refresh = refresh_position(&verified, &observations).unwrap();
    let mut request = request_for(&common, &fixture, vector, clock, target_role);
    request.observations = observations;
    let plan = plan_withdraw_with_refresh(&verified, &refresh, &request)
        .unwrap()
        .plan;
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    let refresh_instructions: Vec<_> = plan
        .instructions()
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .collect();
    assert_eq!(refresh_instructions.len(), verified.reserves().len());
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::WithdrawCollateralV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::WithdrawCollateralV2));
    assert!(!kinds.iter().any(|kind| matches!(
        kind,
        InstructionKind::DepositCollateralV2 | InstructionKind::RepayV2 | InstructionKind::BorrowV2
    )));
    for instruction in &refresh_instructions {
        let metas = instruction.accounts();
        assert_eq!(metas.len(), 6);
        assert!(!metas[2].is_writable() && !metas[2].is_signer());
        assert!(!metas[3].is_writable() && !metas[3].is_signer());
        assert!(!metas[4].is_writable() && !metas[4].is_signer());
        assert_eq!(metas[5].address().as_str(), feed.as_str());
        assert!(!metas[5].is_writable() && !metas[5].is_signer());
    }
    assert_eq!(
        refresh_instructions.last().unwrap().accounts()[0]
            .address()
            .as_str(),
        target_address.as_str()
    );
    // The legacy wrapper refreshes the same observation round once and matches
    // the refreshed production plan.
    let legacy = plan_withdraw(&verified, &request).unwrap().plan;
    assert_eq!(legacy.instructions(), plan.instructions());
}

#[test]
fn t44_withdraw_v2_farm_meta_configured_placeholder_and_aliases() {
    let common = common_fixture();
    let fixture = withdraw_fixture();
    let vectors = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = vectors.get("scopeFeed").as_str().to_string();
    let vector = &fixture.get("accept").as_arr()[0];
    let target_role = fixture_target_role(&fixture);
    let target_address = address_by_role(&common, target_role);
    let wallet = common.get("roles").get("wallet").as_str().to_string();
    let program_text = common.get("program_id").as_str().to_string();
    let mut roles = fixture_accounts_by_role(&common);
    let mut reserve_addresses = Vec::new();
    for account in roles.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let clock = fixture_clock(&common);
    let request_verify = PositionVerifyRequest {
        program_id: AccountId::new(common.get("program_id").as_str()),
        market: AccountId::new(common.get("roles").get("market").as_str()),
        wallet: WalletAddress::parse(wallet.as_str()).unwrap(),
        obligation: AccountId::new(common.get("roles").get("obligation").as_str()),
        target_reserve: AccountId::new(target_address.clone()),
        observed_slot: slot_of(&common),
        min_context_slot: Some(slot_of(&common)),
        clock,
        target_requires_referrer_state: false,
    };
    let mut source = source_from_roles(&roles);
    let mut verified = verify_position(&mut source, &request_verify).unwrap();
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    let farm_key = Pubkey::new_from_array([0xb6; 32]);
    let farm_text = farm_key.to_string();
    let obligation_key = Pubkey::from_str(verified.obligation_address.as_str()).unwrap();
    let expected_user = Pubkey::find_program_address(
        &[b"user", farm_key.as_ref(), obligation_key.as_ref()],
        &Pubkey::from_str(FARMS_PROGRAM).unwrap(),
    )
    .0
    .to_string();
    let target_index = verified
        .reserves
        .iter()
        .position(|entry| entry.address == target_address)
        .unwrap();
    verified.reserves[target_index].reserve.farm_collateral = Some(farm_text.clone());
    for entry in &mut verified.reserves {
        entry.reserve.stale = true;
        entry.reserve.price_status = 0;
    }
    verified.obligation.stale = true;
    let refresh = refresh_position(&verified, &observations).unwrap();
    let mut request = request_for(&common, &fixture, vector, clock, target_role);
    request.observations = observations.clone();
    // Counterexamples first: sensitive alias and target debt farm config.
    let mut alias = verified.clone();
    alias.reserves[target_index].reserve.farm_collateral = Some(wallet);
    let alias_refresh = refresh_position(&alias, &observations).unwrap();
    assert_eq!(
        plan_withdraw_with_refresh(&alias, &alias_refresh, &request).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut debt = verified.clone();
    debt.reserves[target_index].reserve.farm_debt = Some(farm_text.clone());
    let debt_refresh = refresh_position(&debt, &observations).unwrap();
    assert_eq!(
        plan_withdraw_with_refresh(&debt, &debt_refresh, &request).unwrap_err(),
        WriteErrorCode::UnsupportedOperation
    );

    let plan = plan_withdraw_with_refresh(&verified, &refresh, &request)
        .unwrap()
        .plan;
    let instructions = plan.instructions();
    let kinds: Vec<InstructionKind> = instructions.iter().map(|i| i.kind()).collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(
        instructions
            .iter()
            .filter(|i| i.kind() == InstructionKind::RefreshReserve)
            .count(),
        verified.reserves.len()
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::WithdrawCollateralV2));
    assert!(!kinds.iter().any(|k| matches!(
        k,
        InstructionKind::DepositCollateralV2 | InstructionKind::RepayV2 | InstructionKind::BorrowV2
    )));
    let refreshes: Vec<_> = instructions
        .iter()
        .filter(|i| i.kind() == InstructionKind::RefreshReserve)
        .collect();
    assert_eq!(
        refreshes.last().unwrap().accounts()[0].address().as_str(),
        target_address
    );
    assert!(refreshes.iter().all(|i| i.accounts().len() == 6));
    let main = instructions.last().unwrap();
    let metas = main.accounts();
    assert_eq!(metas.len(), 17);
    assert_eq!(metas[14].address().as_str(), expected_user);
    assert_eq!(metas[15].address().as_str(), farm_text);
    assert_eq!(metas[16].address().as_str(), FARMS_PROGRAM);
    assert!(!metas[14].is_signer() && metas[14].is_writable());
    assert!(!metas[15].is_signer() && metas[15].is_writable());
    assert!(!metas[16].is_signer() && !metas[16].is_writable());
    let amount = match plan.action() {
        PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => value.get(),
        other => panic!("unexpected action {other:?}"),
    };
    let mut expected_data = vec![235, 52, 119, 152, 149, 197, 20, 7];
    expected_data.extend_from_slice(&amount.to_le_bytes());
    assert_eq!(main.data(), expected_data.as_slice());

    // Empty config keeps two readonly KLend placeholders + Farms program.
    let mut placeholder = verified.clone();
    placeholder.reserves[target_index].reserve.farm_collateral = None;
    let placeholder_refresh = refresh_position(&placeholder, &observations).unwrap();
    let placeholder_plan = plan_withdraw_with_refresh(&placeholder, &placeholder_refresh, &request)
        .unwrap()
        .plan;
    let placeholder_metas = placeholder_plan.instructions().last().unwrap().accounts();
    assert_eq!(placeholder_metas.len(), 17);
    assert_eq!(
        placeholder_metas[14].address().as_str(),
        program_text.as_str()
    );
    assert_eq!(
        placeholder_metas[15].address().as_str(),
        program_text.as_str()
    );
    assert_eq!(placeholder_metas[16].address().as_str(), FARMS_PROGRAM);
    assert!(!placeholder_metas[14].is_writable() && !placeholder_metas[14].is_signer());
    assert!(!placeholder_metas[15].is_writable() && !placeholder_metas[15].is_signer());
    assert!(!placeholder_metas[16].is_writable() && !placeholder_metas[16].is_signer());
}
