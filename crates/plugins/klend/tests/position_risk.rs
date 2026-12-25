#![allow(dead_code)]

#[path = "../src/fixed.rs"]
mod fixed;
#[path = "../src/layout.rs"]
mod layout;
#[path = "../src/position_risk.rs"]
mod position_risk;

use std::collections::BTreeMap;
use std::path::PathBuf;

use fixed::{SCALE_SF, ScaledFactor, WideUint};
use layout::*;
use position_risk::*;

// ------------------------- minimal fixture JSON reader -------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(map) => map
                .get(key)
                .unwrap_or_else(|| panic!("missing key {key} in {self:?}")),
            _ => panic!("not an object when reading {key}"),
        }
    }
    fn opt(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }
    fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Json::Obj(map) => map,
            _ => panic!("not an object: {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("not an array: {self:?}"),
        }
    }
    fn as_bool(&self) -> bool {
        match self {
            Json::Bool(value) => *value,
            Json::Number(text) | Json::Str(text) => match text.as_str() {
                "true" => true,
                "false" => false,
                _ => panic!("not a bool: {self:?}"),
            },
            _ => panic!("not a bool: {self:?}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) | Json::Number(text) => text,
            _ => panic!("not a string: {self:?}"),
        }
    }
    fn as_u64(&self) -> u64 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u64: {self:?}"))
    }
    fn as_u32(&self) -> u32 {
        u32::try_from(self.as_u64()).unwrap()
    }
    fn as_u16(&self) -> u16 {
        u16::try_from(self.as_u64()).unwrap()
    }
    fn as_u8(&self) -> u8 {
        u8::try_from(self.as_u64()).unwrap()
    }
    fn as_u128(&self) -> u128 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u128: {self:?}"))
    }
    fn as_i64(&self) -> i64 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not i64: {self:?}"))
    }
    fn nullable_str(&self) -> Option<String> {
        match self {
            Json::Null => None,
            _ => Some(self.as_str().to_string()),
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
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
        assert_eq!(self.pos, self.bytes.len(), "trailing JSON bytes");
        value
    }
    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek().expect("unexpected end") {
            b'{' => self.object(),
            b'[' => self.array(),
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
            b'-' | b'0'..=b'9' => self.number(),
            other => panic!("unexpected byte {other} at {}", self.pos),
        }
    }
    fn object(&mut self) -> Json {
        self.expect(b'{');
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
                    break;
                }
                other => panic!("bad object byte {other:?} at {}", self.pos),
            }
        }
        Json::Obj(map)
    }
    fn array(&mut self) -> Json {
        self.expect(b'[');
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
                    break;
                }
                other => panic!("bad array byte {other:?} at {}", self.pos),
            }
        }
        Json::Arr(items)
    }
    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut text = String::new();
        loop {
            let byte = self.peek().expect("unterminated string");
            self.pos += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escaped = self.peek().expect("bad escape");
                    self.pos += 1;
                    match escaped {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        other => panic!("unsupported escape \\{}", other as char),
                    }
                }
                other => text.push(other as char),
            }
        }
        text
    }
    fn number(&mut self) -> Json {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        Json::Number(
            std::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap()
                .to_string(),
        )
    }
    fn literal(&mut self, expected: &str) {
        let slice = &self.bytes[self.pos..self.pos + expected.len()];
        assert_eq!(slice, expected.as_bytes());
        self.pos += expected.len();
    }
    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }
    fn expect(&mut self, expected: u8) {
        assert_eq!(self.peek(), Some(expected), "expected byte at {}", self.pos);
        self.pos += 1;
    }
}

fn risk_fixture() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/klend/position/risk.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    JsonParser::new(&text).parse()
}

fn vectors(fixture: &Json, category: &str, section: &str) -> Vec<Json> {
    fixture
        .get("vectors")
        .get(category)
        .get(section)
        .as_arr()
        .to_vec()
}

// ------------------------- decoded struct builders -------------------------

fn default_curve() -> [DecodedCurvePoint; 11] {
    core::array::from_fn(|index| DecodedCurvePoint {
        utilization_rate_bps: (index as u32) * 1000,
        borrow_rate_bps: (index as u32) * 100,
    })
}

fn default_withdrawal_caps() -> DecodedWithdrawalCaps {
    DecodedWithdrawalCaps {
        config_capacity: 0,
        current_total: 0,
        last_interval_start_timestamp: 0,
        config_interval_length_seconds: 0,
    }
}

fn default_reserve() -> DecodedReserve {
    DecodedReserve {
        version: 1,
        last_update_slot: 99,
        last_update_timestamp: 999_000,
        stale: false,
        price_status: 63,
        lending_market: "market".to_string(),
        farm_collateral: None,
        farm_debt: None,
        mint: "mint".to_string(),
        supply_vault: "supply".to_string(),
        fee_vault: "fee".to_string(),
        mint_decimals: 6,
        total_available_amount: 1_000_000_000_000,
        borrowed_amount_sf: 0,
        market_price_sf: SCALE_SF,
        market_price_last_updated_ts: 999_000,
        deposit_limit_crossed_timestamp: 0,
        borrow_limit_crossed_timestamp: 0,
        cumulative_borrow_rate_sf: ScaledFactor::from_limbs([SCALE_SF as u64, 0, 0, 0]),
        accumulated_protocol_fees_sf: 0,
        accumulated_referrer_fees_sf: 0,
        pending_referrer_fees_sf: 0,
        absolute_referral_rate_sf: 0,
        token_program: None,
        rewards_amount_available: 0,
        collateral_mint: None,
        collateral_mint_total_supply: 1_000_000_000_000,
        collateral_supply_vault: None,
        status: 0,
        block_ctoken_usage: false,
        emergency_mode: false,
        host_fixed_interest_rate_bps: 0,
        min_deleveraging_bonus_bps: 0,
        early_repay_remaining_interest_pct: 0,
        interest_rate_basis: 0,
        protocol_order_execution_fee_pct: 0,
        protocol_take_rate_pct: 0,
        protocol_liquidation_fee_pct: 0,
        loan_to_value_pct: 80,
        liquidation_threshold_pct: 90,
        min_liquidation_bonus_bps: 0,
        max_liquidation_bonus_bps: 0,
        bad_debt_liquidation_bonus_bps: 0,
        deleveraging_margin_call_period_secs: 0,
        deleveraging_threshold_decrease_bps_per_day: 0,
        origination_fee_sf: 0,
        flash_loan_fee_sf: 0,
        borrow_rate_curve: default_curve(),
        borrow_factor_pct: 100,
        deposit_limit: 1_000_000_000_000_000,
        borrow_limit: 1_000_000_000_000_000,
        token_name: "TKN".to_string(),
        price_heuristic_lower: 0,
        price_heuristic_upper: 0,
        price_heuristic_exp: 0,
        max_twap_divergence_bps: 0,
        max_age_price_seconds: 60,
        max_age_twap_seconds: 60,
        scope_prices: None,
        scope_price_chain: [0; 4],
        scope_twap_chain: [0; 4],
        switchboard_price_oracle: None,
        switchboard_twap_oracle: None,
        pyth_oracle: Some("pyth".to_string()),
        block_price_usage: false,
        deposit_withdrawal_cap: default_withdrawal_caps(),
        debt_withdrawal_cap: default_withdrawal_caps(),
        elevation_groups: [0; 20],
        disable_usage_as_coll_outside_emode: false,
        utilization_limit_block_borrowing_above_pct: 0,
        autodeleverage_enabled: false,
        proposer_authority_locked: false,
        borrow_limit_outside_elevation_group: 1_000_000_000_000_000,
        borrow_limit_against_this_collateral_in_elevation_group: [1_000_000_000_000_000; 32],
        deleveraging_bonus_increase_bps_per_day: 0,
        debt_maturity_timestamp: 0,
        debt_term_seconds: 0,
        rewards_amount_per_accrual_unit: 0,
        permissioned_ops: 0,
        borrowed_amount_outside_elevation_group: 0,
        borrowed_amounts_against_this_reserve_in_elevation_groups: [0; 32],
        queued_collateral_amount: 0,
        next_issued_ticket_sequence_number: 0,
        next_withdrawable_ticket_sequence_number: 0,
    }
}

fn default_group() -> DecodedElevationGroup {
    DecodedElevationGroup {
        max_liquidation_bonus_bps: 0,
        id: 0,
        ltv_pct: 0,
        liquidation_threshold_pct: 0,
        allow_new_loans: false,
        max_reserves_as_collateral: u8::MAX,
        debt_reserve: None,
    }
}

fn default_market() -> DecodedMarket {
    DecodedMarket {
        version: 1,
        bump_seed: 0,
        lending_market_owner: "owner".to_string(),
        lending_market_owner_cached: "owner".to_string(),
        quote_currency: "USD".to_string(),
        referral_fee_bps: 0,
        emergency_mode: false,
        autodeleverage_enabled: false,
        borrow_disabled: false,
        liquidation_max_debt_close_factor_pct: 20,
        insolvency_risk_unhealthy_ltv_pct: 95,
        min_full_liquidation_value_threshold: 0,
        max_liquidatable_debt_market_value_at_once: 0,
        global_allowed_borrow_value: 1_000_000_000_000,
        emergency_council: None,
        elevation_groups: core::array::from_fn(|_| default_group()),
        min_net_value_in_obligation_sf: SCALE_SF / 1_000_000,
        min_value_skip_liquidation_ltv_checks: 0,
        name: "MARKET".to_string(),
        min_value_skip_liquidation_bf_checks: 0,
        individual_autodeleverage_margin_call_period_secs: 0,
        min_initial_deposit_amount: 0,
        obligation_order_execution_enabled: false,
        immutable: false,
        obligation_order_creation_enabled: false,
        price_triggered_liquidation_disabled: false,
        mature_reserve_debt_liquidation_enabled: false,
        obligation_borrow_debt_term_liquidation_enabled: false,
        borrow_order_creation_enabled: false,
        borrow_order_execution_enabled: false,
        proposer_authority: None,
        min_borrow_order_fill_value: 0,
        withdraw_ticket_issuance_enabled: false,
        withdraw_ticket_redemption_enabled: false,
        obligation_borrow_rollover_configuration_enabled: false,
        obligation_borrow_migration_to_fixed_execution_enabled: false,
        withdraw_ticket_cancellation_enabled: false,
        disable_nonce_block: false,
        reserve_rewards_max_apr_bps: 0,
        min_withdraw_queued_liquidity_value: 0,
        fixed_term_rollover_window_duration_seconds: 0,
        open_term_rollover_window_duration_seconds: 0,
        min_partial_rollover_value: 0,
        term_based_full_liquidation_duration_secs: 0,
        permissioning_authority: None,
        permissioned_ops: 0,
        min_obligation_order_execution_value: 0,
    }
}

fn default_borrow_order() -> DecodedBorrowOrder {
    DecodedBorrowOrder {
        debt_liquidity_mint: None,
        remaining_debt_amount: 0,
        filled_debt_destination: None,
        min_debt_term_seconds: 0,
        fillable_until_timestamp: 0,
        placed_at_timestamp: 0,
        last_updated_at_timestamp: 0,
        requested_debt_amount: 0,
        max_borrow_rate_bps: 0,
        active: false,
        enable_auto_rollover_on_filled_borrows: false,
    }
}

fn default_obligation_order() -> DecodedObligationOrder {
    DecodedObligationOrder {
        condition_threshold_sf: 0,
        opportunity_parameter_sf: 0,
        min_execution_bonus_bps: 0,
        max_execution_bonus_bps: 0,
        condition_type: 0,
        opportunity_type: 0,
        max_borrow_rate_bps: 0,
        min_debt_term_seconds: 0,
        debt_mint_address: None,
        collateral_mint_address: None,
    }
}

fn default_obligation() -> DecodedObligation {
    DecodedObligation {
        tag: 0,
        last_update_slot: 99,
        last_update_timestamp: 999_000,
        stale: false,
        price_status: 63,
        lending_market: "market".to_string(),
        owner: "owner".to_string(),
        pending_owner: "11111111111111111111111111111111".to_string(),
        deposits: Vec::new(),
        lowest_reserve_deposit_liquidation_ltv: 255,
        deposited_value_sf: 0,
        borrows: Vec::new(),
        borrow_factor_adjusted_debt_value_sf: 0,
        borrowed_assets_market_value_sf: 0,
        allowed_borrow_value_sf: 0,
        unhealthy_borrow_value_sf: 0,
        elevation_group: 0,
        num_obsolete_deposit_reserves: 0,
        has_debt: 0,
        referrer: "11111111111111111111111111111111".to_string(),
        borrowing_disabled: false,
        autodeleverage_target_ltv_pct: 0,
        lowest_reserve_deposit_max_ltv_pct: 255,
        num_obsolete_borrow_reserves: 0,
        ownership_transfer_state: 0,
        highest_borrow_factor_pct: 100,
        autodeleverage_margin_call_started_timestamp: 0,
        obligation_orders: [default_obligation_order(), default_obligation_order()],
        head_borrow_order: default_borrow_order(),
        tail_borrow_orders: [default_borrow_order(), default_borrow_order()],
    }
}

fn parse_factor(obj: &Json) -> ScaledFactor {
    if let Some(limbs) = obj.opt("cumulative_limbs") {
        ScaledFactor::from_limbs(parse_limbs(limbs))
    } else if let Some(value) = obj.opt("cumulative_sf") {
        ScaledFactor::from_limbs(split_u128(value.as_u128()))
    } else {
        ScaledFactor::from_limbs([SCALE_SF as u64, 0, 0, 0])
    }
}

fn split_u128(value: u128) -> [u64; 4] {
    [value as u64, (value >> 64) as u64, 0, 0]
}

fn parse_limbs(value: &Json) -> [u64; 4] {
    let items = value.as_arr();
    assert_eq!(items.len(), 4);
    [
        items[0].as_u64(),
        items[1].as_u64(),
        items[2].as_u64(),
        items[3].as_u64(),
    ]
}

fn parse_u16x4(value: &Json) -> [u16; 4] {
    let items = value.as_arr();
    assert_eq!(items.len(), 4);
    [
        items[0].as_u16(),
        items[1].as_u16(),
        items[2].as_u16(),
        items[3].as_u16(),
    ]
}

fn parse_curve(value: &Json) -> [DecodedCurvePoint; 11] {
    let items = value.as_arr();
    assert_eq!(items.len(), 11);
    core::array::from_fn(|index| {
        let pair = items[index].as_arr();
        assert_eq!(pair.len(), 2);
        DecodedCurvePoint {
            utilization_rate_bps: pair[0].as_u32(),
            borrow_rate_bps: pair[1].as_u32(),
        }
    })
}

fn parse_curve_overrides(value: &Json, curve: &mut [DecodedCurvePoint; 11]) {
    for (index, pair) in value.as_obj() {
        let slot: usize = index.parse().unwrap();
        let items = pair.as_arr();
        curve[slot] = DecodedCurvePoint {
            utilization_rate_bps: items[0].as_u32(),
            borrow_rate_bps: items[1].as_u32(),
        };
    }
}

fn apply_withdrawal_cap(caps: &mut DecodedWithdrawalCaps, value: &Json) {
    if let Some(item) = value.opt("capacity") {
        caps.config_capacity = item.as_i64();
    }
    if let Some(item) = value.opt("current_total") {
        caps.current_total = item.as_i64();
    }
    if let Some(item) = value.opt("last_interval_start_timestamp") {
        caps.last_interval_start_timestamp = item.as_u64();
    }
    if let Some(item) = value.opt("interval_length_seconds") {
        caps.config_interval_length_seconds = item.as_u64();
    }
}

fn apply_reserve(reserve: &mut DecodedReserve, overrides: &Json) {
    for (key, value) in overrides.as_obj() {
        match key.as_str() {
            "version" => reserve.version = value.as_u64(),
            "last_update_slot" => reserve.last_update_slot = value.as_u64(),
            "last_update_timestamp" => reserve.last_update_timestamp = value.as_u32(),
            "stale" => reserve.stale = value.as_bool(),
            "price_status" => reserve.price_status = value.as_u8(),
            "lending_market" => reserve.lending_market = value.as_str().to_string(),
            "mint" => reserve.mint = value.as_str().to_string(),
            "mint_decimals" => reserve.mint_decimals = value.as_u8(),
            "total_available_amount" => reserve.total_available_amount = value.as_u64(),
            "borrowed_amount_sf" => reserve.borrowed_amount_sf = value.as_u128(),
            "market_price_sf" => reserve.market_price_sf = value.as_u128(),
            "market_price_last_updated_ts" => reserve.market_price_last_updated_ts = value.as_u64(),
            "deposit_limit_crossed_timestamp" => {
                reserve.deposit_limit_crossed_timestamp = value.as_u64()
            }
            "borrow_limit_crossed_timestamp" => {
                reserve.borrow_limit_crossed_timestamp = value.as_u64()
            }
            "cumulative_sf" | "cumulative_limbs" => {
                reserve.cumulative_borrow_rate_sf = parse_factor(overrides)
            }
            "accumulated_protocol_fees_sf" => {
                reserve.accumulated_protocol_fees_sf = value.as_u128()
            }
            "accumulated_referrer_fees_sf" => {
                reserve.accumulated_referrer_fees_sf = value.as_u128()
            }
            "pending_referrer_fees_sf" => reserve.pending_referrer_fees_sf = value.as_u128(),
            "absolute_referral_rate_sf" => reserve.absolute_referral_rate_sf = value.as_u128(),
            "collateral_mint_total_supply" => reserve.collateral_mint_total_supply = value.as_u64(),
            "status" => reserve.status = value.as_u8(),
            "block_ctoken_usage" => reserve.block_ctoken_usage = value.as_bool(),
            "emergency_mode" => reserve.emergency_mode = value.as_bool(),
            "host_fixed_interest_rate_bps" => reserve.host_fixed_interest_rate_bps = value.as_u16(),
            "early_repay_remaining_interest_pct" => {
                reserve.early_repay_remaining_interest_pct = value.as_u8()
            }
            "interest_rate_basis" => reserve.interest_rate_basis = value.as_u8(),
            "protocol_take_rate_pct" => reserve.protocol_take_rate_pct = value.as_u8(),
            "loan_to_value_pct" => reserve.loan_to_value_pct = value.as_u8(),
            "liquidation_threshold_pct" => reserve.liquidation_threshold_pct = value.as_u8(),
            "origination_fee_sf" => reserve.origination_fee_sf = value.as_u64(),
            "borrow_rate_curve" => reserve.borrow_rate_curve = parse_curve(value),
            "borrow_rate_curve_overrides" => {
                parse_curve_overrides(value, &mut reserve.borrow_rate_curve)
            }
            "borrow_factor_pct" => reserve.borrow_factor_pct = value.as_u64(),
            "deposit_limit" => reserve.deposit_limit = value.as_u64(),
            "borrow_limit" => reserve.borrow_limit = value.as_u64(),
            "price_heuristic_lower" => reserve.price_heuristic_lower = value.as_u64(),
            "price_heuristic_upper" => reserve.price_heuristic_upper = value.as_u64(),
            "price_heuristic_exp" => reserve.price_heuristic_exp = value.as_u64(),
            "max_twap_divergence_bps" => reserve.max_twap_divergence_bps = value.as_u64(),
            "max_age_price_seconds" => reserve.max_age_price_seconds = value.as_u64(),
            "max_age_twap_seconds" => reserve.max_age_twap_seconds = value.as_u64(),
            "scope_prices" => reserve.scope_prices = value.nullable_str(),
            "scope_price_chain" => reserve.scope_price_chain = parse_u16x4(value),
            "scope_twap_chain" => reserve.scope_twap_chain = parse_u16x4(value),
            "switchboard_price_oracle" => reserve.switchboard_price_oracle = value.nullable_str(),
            "switchboard_twap_oracle" => reserve.switchboard_twap_oracle = value.nullable_str(),
            "pyth_oracle" => reserve.pyth_oracle = value.nullable_str(),
            "block_price_usage" => reserve.block_price_usage = value.as_bool(),
            "deposit_withdrawal_cap" => {
                apply_withdrawal_cap(&mut reserve.deposit_withdrawal_cap, value)
            }
            "debt_withdrawal_cap" => apply_withdrawal_cap(&mut reserve.debt_withdrawal_cap, value),
            "elevation_groups" => {
                let items = value.as_arr();
                reserve.elevation_groups =
                    core::array::from_fn(|i| items.get(i).map(|v| v.as_u8()).unwrap_or(0));
            }
            "disable_usage_as_coll_outside_emode" => {
                reserve.disable_usage_as_coll_outside_emode = value.as_bool()
            }
            "utilization_limit_block_borrowing_above_pct" => {
                reserve.utilization_limit_block_borrowing_above_pct = value.as_u8()
            }
            "borrow_limit_outside_elevation_group" => {
                reserve.borrow_limit_outside_elevation_group = value.as_u64()
            }
            "borrow_limit_against_this_collateral_in_elevation_group" => {
                let items = value.as_arr();
                assert_eq!(items.len(), 32);
                reserve.borrow_limit_against_this_collateral_in_elevation_group =
                    core::array::from_fn(|i| items[i].as_u64());
            }
            "borrow_limit_against_index" => {
                for (index, item) in value.as_obj() {
                    let slot: usize = index.parse().unwrap();
                    reserve.borrow_limit_against_this_collateral_in_elevation_group[slot] =
                        item.as_u64();
                }
            }
            "debt_maturity_timestamp" => reserve.debt_maturity_timestamp = value.as_u64(),
            "debt_term_seconds" => reserve.debt_term_seconds = value.as_u64(),
            "rewards_amount_per_accrual_unit" => {
                reserve.rewards_amount_per_accrual_unit = value.as_u64()
            }
            "rewards_amount_available" => reserve.rewards_amount_available = value.as_u64(),
            "borrowed_amount_outside_elevation_group" => {
                reserve.borrowed_amount_outside_elevation_group = value.as_u64()
            }
            "borrowed_amounts_against_this_reserve_in_elevation_groups" => {
                let items = value.as_arr();
                assert_eq!(items.len(), 32);
                reserve.borrowed_amounts_against_this_reserve_in_elevation_groups =
                    core::array::from_fn(|i| items[i].as_u64());
            }
            "borrowed_amounts_against_index" => {
                for (index, item) in value.as_obj() {
                    let slot: usize = index.parse().unwrap();
                    reserve.borrowed_amounts_against_this_reserve_in_elevation_groups[slot] =
                        item.as_u64();
                }
            }
            "queued_collateral_amount" => reserve.queued_collateral_amount = value.as_u64(),
            other => panic!("unsupported reserve override {other}"),
        }
    }
}

fn reserve_from(base: &Json, overrides: Option<&Json>) -> DecodedReserve {
    let mut reserve = default_reserve();
    if let Some(base_reserve) = base.opt("reserve") {
        apply_reserve(&mut reserve, base_reserve);
    }
    if let Some(overrides) = overrides {
        apply_reserve(&mut reserve, overrides);
    }
    reserve
}

fn apply_market(market: &mut DecodedMarket, overrides: &Json) {
    for (key, value) in overrides.as_obj() {
        match key.as_str() {
            "referral_fee_bps" => market.referral_fee_bps = value.as_u16(),
            "emergency_mode" => market.emergency_mode = value.as_bool(),
            "borrow_disabled" => market.borrow_disabled = value.as_bool(),
            "global_allowed_borrow_value" => market.global_allowed_borrow_value = value.as_u64(),
            "reserve_rewards_max_apr_bps" => market.reserve_rewards_max_apr_bps = value.as_u16(),
            "min_net_value_in_obligation_sf" => {
                market.min_net_value_in_obligation_sf = value.as_u128()
            }
            "min_value_skip_liquidation_ltv_checks" => {
                market.min_value_skip_liquidation_ltv_checks = value.as_u64()
            }
            "min_value_skip_liquidation_bf_checks" => {
                market.min_value_skip_liquidation_bf_checks = value.as_u64()
            }
            "elevation_groups" => {
                for group in value.as_arr() {
                    let index = group.get("index").as_u64() as usize;
                    let mut target = default_group();
                    target.id = group.get("id").as_u8();
                    target.ltv_pct = group.get("ltv_pct").as_u8();
                    target.liquidation_threshold_pct =
                        group.get("liquidation_threshold_pct").as_u8();
                    target.allow_new_loans = group.get("allow_new_loans").as_bool();
                    target.max_reserves_as_collateral =
                        group.get("max_reserves_as_collateral").as_u8();
                    target.debt_reserve = group.get("debt_reserve").nullable_str();
                    if let Some(bonus) = group.opt("max_liquidation_bonus_bps") {
                        target.max_liquidation_bonus_bps = bonus.as_u16();
                    }
                    market.elevation_groups[index] = target;
                }
            }
            other => panic!("unsupported market override {other}"),
        }
    }
}

fn market_from(base: &Json, overrides: Option<&Json>) -> DecodedMarket {
    let mut market = default_market();
    if let Some(base_market) = base.opt("market") {
        apply_market(&mut market, base_market);
    }
    if let Some(overrides) = overrides {
        apply_market(&mut market, overrides);
    }
    market
}

fn parse_borrow_order(order: &Json) -> DecodedBorrowOrder {
    let mut result = default_borrow_order();
    if !matches!(order, Json::Null) {
        for (key, value) in order.as_obj() {
            match key.as_str() {
                "debt_liquidity_mint" => result.debt_liquidity_mint = value.nullable_str(),
                "remaining_debt_amount" => result.remaining_debt_amount = value.as_u64(),
                "fillable_until_timestamp" => result.fillable_until_timestamp = value.as_u64(),
                "placed_at_timestamp" => result.placed_at_timestamp = value.as_u64(),
                "requested_debt_amount" => result.requested_debt_amount = value.as_u64(),
                "max_borrow_rate_bps" => result.max_borrow_rate_bps = value.as_u32(),
                "active" => result.active = value.as_bool(),
                other => panic!("unsupported borrow order override {other}"),
            }
        }
    }
    result
}

fn parse_deposits(value: &Json) -> Vec<DecodedDeposit> {
    value
        .as_arr()
        .iter()
        .map(|deposit| DecodedDeposit {
            reserve: deposit.get("reserve").as_str().to_string(),
            deposited_certificate_atoms: deposit.get("deposited_certificate_atoms").as_u64(),
            market_value_sf: deposit
                .opt("market_value_sf")
                .map(|v| v.as_u128())
                .unwrap_or(0),
            borrowed_amount_against_this_collateral_in_elevation_group: deposit
                .opt("borrowed_amount_against_this_collateral_in_elevation_group")
                .map(|v| v.as_u64())
                .unwrap_or(0),
        })
        .collect()
}

fn parse_borrows(value: &Json) -> Vec<DecodedBorrow> {
    value
        .as_arr()
        .iter()
        .map(|borrow| DecodedBorrow {
            reserve: borrow.get("reserve").as_str().to_string(),
            cumulative_borrow_rate_sf: parse_factor(borrow),
            last_borrowed_at_timestamp: borrow
                .opt("last_borrowed_at_timestamp")
                .map(|v| v.as_u64())
                .unwrap_or(0),
            borrowed_amount_sf: borrow
                .opt("borrowed_amount_sf")
                .map(|v| v.as_u128())
                .unwrap_or(0),
            market_value_sf: borrow
                .opt("market_value_sf")
                .map(|v| v.as_u128())
                .unwrap_or(0),
            borrow_factor_adjusted_market_value_sf: borrow
                .opt("borrow_factor_adjusted_market_value_sf")
                .map(|v| v.as_u128())
                .unwrap_or(0),
            borrowed_amount_outside_elevation_groups: borrow
                .opt("borrowed_amount_outside_elevation_groups")
                .map(|v| v.as_u64())
                .unwrap_or(0),
            fixed_term_borrow_rollover_config: DecodedFixedTermRollover {
                auto_rollover_enabled: false,
                open_term_allowed: false,
                migration_to_fixed_enabled: false,
                fixed_term_rollover_window_duration_days: 0,
                max_borrow_rate_bps: 0,
                min_debt_term_seconds: 0,
            },
            borrowed_amount_at_expiration: borrow
                .opt("borrowed_amount_at_expiration")
                .map(|v| v.as_u64())
                .unwrap_or(0),
        })
        .collect()
}

fn apply_obligation(obligation: &mut DecodedObligation, overrides: &Json) {
    for (key, value) in overrides.as_obj() {
        match key.as_str() {
            "tag" => obligation.tag = value.as_u64(),
            "last_update_slot" => obligation.last_update_slot = value.as_u64(),
            "last_update_timestamp" => obligation.last_update_timestamp = value.as_u32(),
            "stale" => obligation.stale = value.as_bool(),
            "price_status" => obligation.price_status = value.as_u8(),
            "referrer" => obligation.referrer = value.as_str().to_string(),
            "deposits" => obligation.deposits = parse_deposits(value),
            "borrows" => obligation.borrows = parse_borrows(value),
            "lowest_reserve_deposit_liquidation_ltv" => {
                obligation.lowest_reserve_deposit_liquidation_ltv = value.as_u64()
            }
            "deposited_value_sf" => obligation.deposited_value_sf = value.as_u128(),
            "borrow_factor_adjusted_debt_value_sf" => {
                obligation.borrow_factor_adjusted_debt_value_sf = value.as_u128()
            }
            "borrowed_assets_market_value_sf" => {
                obligation.borrowed_assets_market_value_sf = value.as_u128()
            }
            "allowed_borrow_value_sf" => obligation.allowed_borrow_value_sf = value.as_u128(),
            "unhealthy_borrow_value_sf" => obligation.unhealthy_borrow_value_sf = value.as_u128(),
            "elevation_group" => obligation.elevation_group = value.as_u8(),
            "num_obsolete_deposit_reserves" => {
                obligation.num_obsolete_deposit_reserves = value.as_u8()
            }
            "num_obsolete_borrow_reserves" => {
                obligation.num_obsolete_borrow_reserves = value.as_u8()
            }
            "has_debt" => obligation.has_debt = value.as_u8(),
            "borrowing_disabled" => obligation.borrowing_disabled = value.as_bool(),
            "autodeleverage_target_ltv_pct" => {
                obligation.autodeleverage_target_ltv_pct = value.as_u8()
            }
            "lowest_reserve_deposit_max_ltv_pct" => {
                obligation.lowest_reserve_deposit_max_ltv_pct = value.as_u8()
            }
            "highest_borrow_factor_pct" => obligation.highest_borrow_factor_pct = value.as_u64(),
            "autodeleverage_margin_call_started_timestamp" => {
                obligation.autodeleverage_margin_call_started_timestamp = value.as_u64()
            }
            "head_borrow_order" => obligation.head_borrow_order = parse_borrow_order(value),
            other => panic!("unsupported obligation override {other}"),
        }
    }
}

fn obligation_from(base: &Json, overrides: Option<&Json>) -> DecodedObligation {
    let mut obligation = default_obligation();
    if let Some(base_obligation) = base.opt("obligation") {
        apply_obligation(&mut obligation, base_obligation);
    }
    if let Some(overrides) = overrides {
        apply_obligation(&mut obligation, overrides);
    }
    obligation
}

fn clock_from(base: &Json, overrides: Option<&Json>) -> ChainClock {
    let mut slot = base.get("clock").get("slot").as_u64();
    let mut unix_timestamp = base.get("clock").get("unix_timestamp").as_u64();
    if let Some(overrides) = overrides {
        if let Some(value) = overrides.opt("slot") {
            slot = value.as_u64();
        }
        if let Some(value) = overrides.opt("unix_timestamp") {
            unix_timestamp = value.as_u64();
        }
    }
    ChainClock {
        slot,
        unix_timestamp,
    }
}

fn parse_quote(value: &Json) -> OracleQuote {
    OracleQuote {
        value: value.get("value").as_u128(),
        exponent: value.get("exponent").as_u32(),
        timestamp: value.get("timestamp").as_u64(),
        confidence: value
            .opt("confidence")
            .and_then(|confidence| match confidence {
                Json::Null => None,
                _ => Some(OracleConfidence {
                    value: confidence.get("value").as_u128(),
                    exponent: confidence.get("exponent").as_u32(),
                }),
            }),
        available: value.opt("available").map(|v| v.as_bool()).unwrap_or(true),
    }
}

fn parse_observations(value: &Json) -> Vec<OracleObservation> {
    value
        .as_arr()
        .iter()
        .map(|obs| {
            let kind = match obs.get("kind").as_str() {
                "pyth" => OracleKind::Pyth,
                "switchboard" => OracleKind::Switchboard,
                "scope" => OracleKind::Scope,
                other => panic!("unknown oracle kind {other}"),
            };
            OracleObservation {
                kind,
                address: obs.get("address").as_str().to_string(),
                twap_address: obs.opt("twap_address").and_then(|v| v.nullable_str()),
                price: parse_quote(obs.get("price")),
                twap: obs.opt("twap").and_then(|twap| match twap {
                    Json::Null => None,
                    _ => Some(parse_quote(twap)),
                }),
                full_verification: obs
                    .opt("full_verification")
                    .map(|v| v.as_bool())
                    .unwrap_or(true),
            }
        })
        .collect()
}

fn parse_reserves(base: &Json, overrides: Option<&Json>) -> Vec<PositionReserve> {
    let Some(overrides) = overrides else {
        return Vec::new();
    };
    overrides
        .as_arr()
        .iter()
        .map(|entry| PositionReserve {
            address: entry.get("address").as_str().to_string(),
            reserve: reserve_from(base, Some(entry.get("reserve"))),
        })
        .collect()
}

fn parse_validated_price(value: &Json) -> ValidatedPrice {
    ValidatedPrice {
        price_sf: value.get("price_sf").as_u128(),
        timestamp: value.get("timestamp").as_u64(),
        status: PriceStatusFlags::from_bits_truncate(value.get("status").as_u8()),
    }
}

// ------------------------- expectation helpers -------------------------

fn assert_error<T: std::fmt::Debug>(result: Result<T, RiskError>, expected: &Json) {
    let code = expected.get("code").as_str();
    match result {
        Ok(value) => panic!("expected error {code}, got ok {value:?}"),
        Err(error) => assert_eq!(error.code(), code, "error mismatch: {error:?}"),
    }
}

fn assert_reserve_fields(reserve: &DecodedReserve, expected: &Json) {
    for (key, value) in expected.as_obj() {
        match key.as_str() {
            "cumulative_sf" => {
                let expected_factor = ScaledFactor::from_limbs(split_u128(value.as_u128()));
                assert_eq!(reserve.cumulative_borrow_rate_sf, expected_factor);
            }
            "cumulative_limbs" => {
                let expected_factor = ScaledFactor::from_limbs(parse_limbs(value));
                assert_eq!(reserve.cumulative_borrow_rate_sf, expected_factor);
            }
            "borrowed_amount_sf" => assert_eq!(reserve.borrowed_amount_sf, value.as_u128()),
            "accumulated_protocol_fees_sf" => {
                assert_eq!(reserve.accumulated_protocol_fees_sf, value.as_u128())
            }
            "accumulated_referrer_fees_sf" => {
                assert_eq!(reserve.accumulated_referrer_fees_sf, value.as_u128())
            }
            "pending_referrer_fees_sf" => {
                assert_eq!(reserve.pending_referrer_fees_sf, value.as_u128())
            }
            "absolute_referral_rate_sf" => {
                assert_eq!(reserve.absolute_referral_rate_sf, value.as_u128())
            }
            "total_available_amount" => {
                assert_eq!(reserve.total_available_amount, value.as_u64())
            }
            "market_price_sf" => assert_eq!(reserve.market_price_sf, value.as_u128()),
            "market_price_last_updated_ts" => {
                assert_eq!(reserve.market_price_last_updated_ts, value.as_u64())
            }
            "last_update_slot" => assert_eq!(reserve.last_update_slot, value.as_u64()),
            "last_update_timestamp" => {
                assert_eq!(reserve.last_update_timestamp, value.as_u32())
            }
            "stale" => assert_eq!(reserve.stale, value.as_bool()),
            "price_status" => assert_eq!(reserve.price_status, value.as_u8()),
            "deposit_limit_crossed_timestamp" => {
                assert_eq!(reserve.deposit_limit_crossed_timestamp, value.as_u64())
            }
            "borrow_limit_crossed_timestamp" => {
                assert_eq!(reserve.borrow_limit_crossed_timestamp, value.as_u64())
            }
            "rewards_amount_available" => {
                assert_eq!(reserve.rewards_amount_available, value.as_u64())
            }
            "borrowed_amount_outside_elevation_group" => assert_eq!(
                reserve.borrowed_amount_outside_elevation_group,
                value.as_u64()
            ),
            "borrowed_amounts_against_index" => {
                for (index, item) in value.as_obj() {
                    let slot: usize = index.parse().unwrap();
                    assert_eq!(
                        reserve.borrowed_amounts_against_this_reserve_in_elevation_groups[slot],
                        item.as_u64()
                    );
                }
            }
            other => panic!("unsupported reserve expectation {other}"),
        }
    }
}

fn assert_ratio(
    ratio: Option<FixedRatio>,
    reason: Option<RatioUndefined>,
    expected_bits: &Json,
    expected_reason: &Json,
    expected_ratio: &Json,
) {
    match expected_bits {
        Json::Null => assert!(ratio.is_none(), "expected undefined ratio"),
        _ => {
            let ratio = ratio.expect("expected defined ratio");
            assert_eq!(ratio.bits, expected_bits.as_u128());
            if !matches!(expected_ratio, Json::Null) {
                assert_eq!(ratio.as_fraction_string(), expected_ratio.as_str());
            }
        }
    }
    match expected_reason {
        Json::Null => assert!(reason.is_none(), "expected no undefined reason"),
        _ => assert_eq!(
            reason.expect("expected undefined reason").code(),
            expected_reason.as_str()
        ),
    }
}

fn assert_health(health: &HealthMetrics, expected: &Json) {
    if let Some(value) = expected.opt("deposited_value_sf") {
        assert_eq!(health.deposited_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("borrowed_assets_market_value_sf") {
        assert_eq!(health.borrowed_assets_market_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("borrow_factor_adjusted_debt_value_sf") {
        assert_eq!(health.borrow_factor_adjusted_debt_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("allowed_borrow_value_sf") {
        assert_eq!(health.allowed_borrow_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("unhealthy_borrow_value_sf") {
        assert_eq!(health.unhealthy_borrow_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("borrowable_value_sf") {
        assert_eq!(health.borrowable_value_sf, value.as_u128());
    }
    if let Some(value) = expected.opt("ltv_bits") {
        assert_ratio(
            health.ltv,
            health.ltv_undefined,
            value,
            expected.get("ltv_reason"),
            expected.get("ltv_ratio"),
        );
    }
    if let Some(value) = expected.opt("raw_ltv_bits") {
        assert_ratio(
            health.raw_ltv,
            health.raw_ltv_undefined,
            value,
            expected.get("raw_ltv_reason"),
            expected.get("raw_ltv_ratio"),
        );
    }
    if let Some(value) = expected.opt("health_bits") {
        assert_ratio(
            health.health,
            health.health_undefined,
            value,
            expected.get("health_reason"),
            expected.get("health_ratio"),
        );
    }
}

fn assert_obligation_fields(obligation: &DecodedObligation, expected: &Json) {
    for (key, value) in expected.as_obj() {
        match key.as_str() {
            "deposited_value_sf" => {
                assert_eq!(obligation.deposited_value_sf, value.as_u128())
            }
            "borrowed_assets_market_value_sf" => {
                assert_eq!(obligation.borrowed_assets_market_value_sf, value.as_u128())
            }
            "borrow_factor_adjusted_debt_value_sf" => assert_eq!(
                obligation.borrow_factor_adjusted_debt_value_sf,
                value.as_u128()
            ),
            "allowed_borrow_value_sf" => {
                assert_eq!(obligation.allowed_borrow_value_sf, value.as_u128())
            }
            "unhealthy_borrow_value_sf" => {
                assert_eq!(obligation.unhealthy_borrow_value_sf, value.as_u128())
            }
            "lowest_reserve_deposit_liquidation_ltv" => assert_eq!(
                obligation.lowest_reserve_deposit_liquidation_ltv,
                value.as_u64()
            ),
            "lowest_reserve_deposit_max_ltv_pct" => {
                assert_eq!(obligation.lowest_reserve_deposit_max_ltv_pct, value.as_u8())
            }
            "num_obsolete_deposit_reserves" => {
                assert_eq!(obligation.num_obsolete_deposit_reserves, value.as_u8())
            }
            "num_obsolete_borrow_reserves" => {
                assert_eq!(obligation.num_obsolete_borrow_reserves, value.as_u8())
            }
            "borrowing_disabled" => {
                assert_eq!(obligation.borrowing_disabled, value.as_bool())
            }
            "highest_borrow_factor_pct" => {
                assert_eq!(obligation.highest_borrow_factor_pct, value.as_u64())
            }
            "has_debt" => assert_eq!(obligation.has_debt, value.as_u8()),
            "last_update_slot" => {
                assert_eq!(obligation.last_update_slot, value.as_u64())
            }
            "last_update_timestamp" => {
                assert_eq!(obligation.last_update_timestamp, value.as_u32())
            }
            "stale" => assert_eq!(obligation.stale, value.as_bool()),
            "price_status" => assert_eq!(obligation.price_status, value.as_u8()),
            "deposits" => {
                for (index, expected_deposit) in value.as_arr().iter().enumerate() {
                    let deposit = &obligation.deposits[index];
                    for (key, item) in expected_deposit.as_obj() {
                        match key.as_str() {
                            "market_value_sf" => {
                                assert_eq!(deposit.market_value_sf, item.as_u128())
                            }
                            "borrowed_amount_against_this_collateral_in_elevation_group" => {
                                assert_eq!(
                                    deposit
                                        .borrowed_amount_against_this_collateral_in_elevation_group,
                                    item.as_u64()
                                )
                            }
                            other => panic!("unsupported deposit expectation {other}"),
                        }
                    }
                }
            }
            "borrows" => {
                for (index, expected_borrow) in value.as_arr().iter().enumerate() {
                    let borrow = &obligation.borrows[index];
                    for (key, item) in expected_borrow.as_obj() {
                        match key.as_str() {
                            "borrowed_amount_sf" => {
                                assert_eq!(borrow.borrowed_amount_sf, item.as_u128())
                            }
                            "market_value_sf" => {
                                assert_eq!(borrow.market_value_sf, item.as_u128())
                            }
                            "borrow_factor_adjusted_market_value_sf" => assert_eq!(
                                borrow.borrow_factor_adjusted_market_value_sf,
                                item.as_u128()
                            ),
                            "borrowed_amount_outside_elevation_groups" => assert_eq!(
                                borrow.borrowed_amount_outside_elevation_groups,
                                item.as_u64()
                            ),
                            "cumulative_sf" => {
                                assert_eq!(
                                    borrow.cumulative_borrow_rate_sf,
                                    ScaledFactor::from_limbs(split_u128(item.as_u128()))
                                )
                            }
                            "cumulative_limbs" => {
                                assert_eq!(
                                    borrow.cumulative_borrow_rate_sf,
                                    ScaledFactor::from_limbs(parse_limbs(item))
                                )
                            }
                            "borrowed_amount_at_expiration" => {
                                assert_eq!(borrow.borrowed_amount_at_expiration, item.as_u64())
                            }
                            other => panic!("unsupported borrow expectation {other}"),
                        }
                    }
                }
            }
            "head_borrow_order_default" => {
                let expect_default = value.as_bool();
                let default = default_borrow_order();
                assert_eq!(obligation.head_borrow_order == default, expect_default);
            }
            other => panic!("unsupported obligation expectation {other}"),
        }
    }
}

// ------------------------- tests -------------------------

#[test]
fn t11b_fixture_metadata_and_vectors_are_nonzero() {
    let fixture = risk_fixture();
    assert_eq!(
        fixture.get("task").as_str(),
        "T11b full-position interest and risk"
    );
    let vectors = fixture.get("vectors");
    let expected_sections: &[(&str, &str)] = &[
        ("interest_curve", "reject"),
        ("interest_curve", "accept"),
        ("obligation_accrual", "reject"),
        ("obligation_accrual", "accept"),
        ("reserve_refresh", "reject"),
        ("reserve_refresh", "accept"),
        ("price", "reject"),
        ("price", "accept"),
        ("borrow_factor", "reject"),
        ("borrow_factor", "accept"),
        ("health", "reject"),
        ("health", "accept"),
        ("obligation_refresh", "reject"),
        ("obligation_refresh", "accept"),
        ("limits", "reserve_limits_reject"),
        ("limits", "reserve_limits_accept"),
        ("limits", "borrowable_reject"),
        ("limits", "borrowable_accept"),
        ("limits", "check_reject"),
        ("limits", "check_accept"),
    ];
    let mut count = 0usize;
    for (category, section) in expected_sections {
        let items = vectors.get(category).get(section).as_arr();
        assert!(
            !items.is_empty(),
            "empty fixture section {category}.{section}"
        );
        count += items.len();
    }
    for (category, sections) in vectors.as_obj() {
        for (section, items) in sections.as_obj() {
            assert!(
                !items.as_arr().is_empty(),
                "empty fixture section {category}.{section}"
            );
        }
    }
    assert_eq!(count, 172, "fixture vector count changed");
    assert!(count >= 30, "expected broad vector coverage, got {count}");
}

#[test]
fn t11b_interest_curve_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");
    let rejects = vectors(&fixture, "interest_curve", "reject");
    for vector in &rejects {
        let mut reserve = reserve_from(base, vector.opt("reserve"));
        if let Some(overrides) = vector.opt("curve_overrides") {
            parse_curve_overrides(overrides, &mut reserve.borrow_rate_curve);
        }
        let utilization = vector.get("utilization_sf").as_u128();
        let result = get_borrow_rate_sf(&reserve.borrow_rate_curve, utilization);
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "interest_curve", "accept");
    for vector in &accepts {
        let mut reserve = reserve_from(base, vector.opt("reserve"));
        if let Some(overrides) = vector.opt("curve_overrides") {
            parse_curve_overrides(overrides, &mut reserve.borrow_rate_curve);
        }
        let utilization = vector.get("utilization_sf").as_u128();
        let result = get_borrow_rate_sf(&reserve.borrow_rate_curve, utilization)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_eq!(
            result,
            vector.get("expected_rate_sf").as_u128(),
            "{}",
            vector.get("id").as_str()
        );
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_obligation_accrual_reject_before_accept() {
    let fixture = risk_fixture();
    let rejects = vectors(&fixture, "obligation_accrual", "reject");
    for vector in &rejects {
        let old_factor = ScaledFactor::from_parts(
            WideUint::from_limbs_256(parse_limbs(vector.get("old_limbs"))),
            vector.get("old_scale").as_u8(),
        );
        let new_factor = ScaledFactor::from_parts(
            WideUint::from_limbs_256(parse_limbs(vector.get("new_limbs"))),
            vector.get("new_scale").as_u8(),
        );
        let result =
            accrue_borrow_debt_sf(vector.get("old_sf").as_u128(), &old_factor, &new_factor);
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "obligation_accrual", "accept");
    for vector in &accepts {
        let old_factor = ScaledFactor::from_parts(
            WideUint::from_limbs_256(parse_limbs(vector.get("old_limbs"))),
            vector.get("old_scale").as_u8(),
        );
        let new_factor = ScaledFactor::from_parts(
            WideUint::from_limbs_256(parse_limbs(vector.get("new_limbs"))),
            vector.get("new_scale").as_u8(),
        );
        let result =
            accrue_borrow_debt_sf(vector.get("old_sf").as_u128(), &old_factor, &new_factor)
                .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_eq!(
            result,
            vector.get("expected_sf").as_u128(),
            "{}",
            vector.get("id").as_str()
        );
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_reserve_refresh_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");
    let rejects = vectors(&fixture, "reserve_refresh", "reject");
    for vector in &rejects {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let market = market_from(base, vector.opt("market"));
        let clock = clock_from(base, vector.opt("clock"));
        let price = vector
            .opt("price")
            .filter(|v| !matches!(v, Json::Null))
            .map(parse_validated_price);
        let result = refresh_reserve("reserve_a", &reserve, &market, &clock, price.as_ref());
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "reserve_refresh", "accept");
    for vector in &accepts {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let market = market_from(base, vector.opt("market"));
        let clock = clock_from(base, vector.opt("clock"));
        let result = if vector
            .opt("refresh_with_oracles")
            .map(|v| v.as_bool())
            .unwrap_or(false)
        {
            let observations = vector
                .opt("observations")
                .map(parse_observations)
                .unwrap_or_default();
            refresh_reserve_with_oracles("reserve_a", &reserve, &market, &clock, &observations)
        } else {
            let price = vector
                .opt("price")
                .filter(|v| !matches!(v, Json::Null))
                .map(parse_validated_price);
            refresh_reserve("reserve_a", &reserve, &market, &clock, price.as_ref())
        }
        .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_reserve_fields(&result.reserve, vector.get("expected"));
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_price_validation_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");
    let rejects = vectors(&fixture, "price", "reject");
    for vector in &rejects {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let clock = clock_from(base, vector.opt("clock"));
        let observations = vector
            .opt("observations")
            .map(parse_observations)
            .unwrap_or_default();
        let result = resolve_reserve_price(&reserve, &clock, &observations);
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "price", "accept");
    for vector in &accepts {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let clock = clock_from(base, vector.opt("clock"));
        let observations = vector
            .opt("observations")
            .map(parse_observations)
            .unwrap_or_default();
        let result = resolve_reserve_price(&reserve, &clock, &observations)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        let expected = vector.get("expected");
        match expected.get("outcome").as_str() {
            "none" => assert!(
                result.is_none(),
                "{}: expected no price",
                vector.get("id").as_str()
            ),
            "some" => {
                let price = result
                    .unwrap_or_else(|| panic!("{}: missing price", vector.get("id").as_str()));
                assert_eq!(price.price_sf, expected.get("price_sf").as_u128());
                assert_eq!(price.timestamp, expected.get("timestamp").as_u64());
                assert_eq!(price.status.bits(), expected.get("status").as_u8());
            }
            other => panic!("unknown outcome {other}"),
        }
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_borrow_factor_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");
    let rejects = vectors(&fixture, "borrow_factor", "reject");
    for vector in &rejects {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let result = borrow_factor_sf(&reserve, vector.get("is_in_elevation_group").as_bool());
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "borrow_factor", "accept");
    for vector in &accepts {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let result = borrow_factor_sf(&reserve, vector.get("is_in_elevation_group").as_bool())
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_eq!(
            result,
            vector.get("expected_sf").as_u128(),
            "{}",
            vector.get("id").as_str()
        );
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_health_and_zero_denominators_reject_before_accept() {
    let fixture = risk_fixture();
    let rejects = vectors(&fixture, "health", "reject");
    for vector in &rejects {
        let result = health_metrics(
            vector.get("deposited_value_sf").as_u128(),
            vector.get("borrowed_assets_market_value_sf").as_u128(),
            vector.get("borrow_factor_adjusted_debt_value_sf").as_u128(),
            vector.get("allowed_borrow_value_sf").as_u128(),
            vector.get("unhealthy_borrow_value_sf").as_u128(),
        );
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "health", "accept");
    for vector in &accepts {
        let health = health_metrics(
            vector.get("deposited_value_sf").as_u128(),
            vector.get("borrowed_assets_market_value_sf").as_u128(),
            vector.get("borrow_factor_adjusted_debt_value_sf").as_u128(),
            vector.get("allowed_borrow_value_sf").as_u128(),
            vector.get("unhealthy_borrow_value_sf").as_u128(),
        )
        .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_health(&health, vector.get("expected"));
    }
    assert!(!accepts.is_empty());
}

#[test]
fn t11b_obligation_refresh_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");
    let rejects = vectors(&fixture, "obligation_refresh", "reject");
    for vector in &rejects {
        let obligation = obligation_from(base, vector.opt("obligation"));
        let market = market_from(base, vector.opt("market"));
        let clock = clock_from(base, vector.opt("clock"));
        let reserves = parse_reserves(base, vector.opt("reserves"));
        let result = refresh_obligation(&obligation, &market, &clock, &reserves);
        assert_error(result, vector.get("expected"));
    }
    assert!(!rejects.is_empty());
    let accepts = vectors(&fixture, "obligation_refresh", "accept");
    for vector in &accepts {
        let obligation = obligation_from(base, vector.opt("obligation"));
        let market = market_from(base, vector.opt("market"));
        let clock = clock_from(base, vector.opt("clock"));
        let reserves = parse_reserves(base, vector.opt("reserves"));
        let result = refresh_obligation(&obligation, &market, &clock, &reserves)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        let expected = vector.get("expected");
        assert_obligation_fields(&result.obligation, expected.get("obligation"));
        assert_health(&result.health_before, expected.get("health_before"));
        assert_health(&result.health_after, expected.get("health_after"));
        if let Some(expected_reserves) = expected.opt("reserves") {
            for expected_reserve in expected_reserves.as_arr() {
                let address = expected_reserve.get("address").as_str();
                let actual = result
                    .reserves
                    .iter()
                    .find(|entry| entry.address == address)
                    .unwrap_or_else(|| panic!("missing refreshed reserve {address}"));
                assert_reserve_fields(&actual.reserve, expected_reserve.get("reserve"));
            }
        }
    }
    assert!(!accepts.is_empty());
}

fn assert_reserve_limits(limits: &ReserveLimits, expected: &Json) {
    for (key, value) in expected.as_obj() {
        match key.as_str() {
            "total_supply_sf" => assert_eq!(limits.total_supply_sf, value.as_u128()),
            "total_borrow_sf" => assert_eq!(limits.total_borrow_sf, value.as_u128()),
            "utilization_rate_sf" => {
                assert_eq!(limits.utilization_rate_sf, value.as_u128())
            }
            "current_borrow_rate_sf" => {
                assert_eq!(limits.current_borrow_rate_sf, value.as_u128())
            }
            "remaining_borrow_capacity_sf" => {
                assert_eq!(limits.remaining_borrow_capacity_sf, value.as_u128())
            }
            "freely_available_liquidity_atoms" => {
                assert_eq!(limits.freely_available_liquidity_atoms, value.as_u64())
            }
            "queued_liquidity_atoms" => {
                assert_eq!(limits.queued_liquidity_atoms, value.as_u64())
            }
            "deposit_limit_crossed" => {
                assert_eq!(limits.deposit_limit_crossed, value.as_bool())
            }
            "borrow_limit_crossed" => {
                assert_eq!(limits.borrow_limit_crossed, value.as_bool())
            }
            "deposit_withdrawal_cap_remaining_atoms" => assert_eq!(
                limits.deposit_withdrawal_cap_remaining_atoms,
                value.as_u64()
            ),
            "debt_withdrawal_cap_remaining_atoms" => {
                assert_eq!(limits.debt_withdrawal_cap_remaining_atoms, value.as_u64())
            }
            "borrowable_outside_group_atoms" => match value {
                Json::Obj(_) => {
                    let actual = limits.borrowable_outside_group_atoms.clone();
                    assert_error(actual, value);
                }
                Json::Null => assert!(limits.borrowable_outside_group_atoms.is_err()),
                _ => assert_eq!(
                    limits
                        .borrowable_outside_group_atoms
                        .clone()
                        .expect("borrowable outside group"),
                    value.as_u64()
                ),
            },
            other => panic!("unsupported reserve limits expectation {other}"),
        }
    }
}

fn run_check(base: &Json, vector: &Json) -> Result<(), RiskError> {
    match vector.get("kind").as_str() {
        "utilization_limit" => {
            let reserve = reserve_from(base, vector.opt("reserve"));
            check_below_reserve_utilization_limit(
                &reserve,
                vector.get("borrow_amount_sf").as_u128(),
            )
        }
        "borrow_limit" => {
            let reserve = reserve_from(base, vector.opt("reserve"));
            check_below_reserve_borrow_limit(&reserve, vector.get("borrow_amount_sf").as_u128())
        }
        "outside_group_limit" => {
            let reserve = reserve_from(base, vector.opt("reserve"));
            check_outside_elevation_group_borrow_limit(&reserve)
        }
        "allowed_borrow_value" => {
            let reserve = reserve_from(base, vector.opt("reserve"));
            let obligation = obligation_from(base, vector.opt("obligation"));
            check_below_obligation_allowed_borrow_value(
                &obligation,
                &reserve,
                vector.get("borrowed_increase_fraction_sf").as_u128(),
            )
        }
        "borrow_possible" => {
            let reserve = reserve_from(base, vector.opt("reserve"));
            let market = market_from(base, vector.opt("market"));
            let obligation = obligation_from(base, vector.opt("obligation"));
            let clock = clock_from(base, vector.opt("clock"));
            check_borrow_possible(&market, &reserve, &obligation, &clock)
        }
        "group_limits" => {
            let market = market_from(base, vector.opt("market"));
            let obligation = obligation_from(base, vector.opt("obligation"));
            let reserves = match vector.opt("reserves") {
                Some(_) => parse_reserves(base, vector.opt("reserves")),
                None => vec![PositionReserve {
                    address: "reserve_a".to_string(),
                    reserve: reserve_from(base, None),
                }],
            };
            check_elevation_group_limits(&obligation, &market, &reserves)
        }
        "post_borrow" => check_post_borrow_invariants(
            vector.get("new_total_bf_debt_sf").as_u128(),
            vector.get("new_total_no_bf_debt_sf").as_u128(),
            vector.get("deposited_value_sf").as_u128(),
            vector.get("unhealthy_borrow_value_sf").as_u128(),
            vector.get("new_liquidity_asset_mv_sf").as_u128(),
            vector.get("min_net_value_sf").as_u128(),
        ),
        "post_withdraw" => check_post_withdraw_invariants(
            vector.get("new_total_deposited_sf").as_u128(),
            vector.get("new_unhealthy_borrow_value_sf").as_u128(),
            vector.get("new_total_no_bf_debt_sf").as_u128(),
            vector.get("new_total_bf_debt_sf").as_u128(),
        ),
        "post_repay" => check_post_repay_invariants(
            vector.get("previous_total_bf_debt_sf").as_u128(),
            vector.get("new_total_bf_debt_sf").as_u128(),
            vector.get("total_deposited_sf").as_u128(),
            vector.get("remaining_borrow_borrowed_amount_sf").as_u128(),
            vector.get("new_liquidity_asset_mv_sf").as_u128(),
            vector.get("min_net_value_sf").as_u128(),
        ),
        "post_deposit" => check_post_deposit_invariants(
            vector.get("old_total_bf_debt_sf").as_u128(),
            vector.get("old_deposited_value_sf").as_u128(),
            vector.get("new_total_deposited_sf").as_u128(),
            vector.get("new_collateral_asset_mv_sf").as_u128(),
            vector.get("min_net_value_sf").as_u128(),
        ),
        other => panic!("unknown check kind {other}"),
    }
}

#[test]
fn t11b_limits_caps_and_comparisons_reject_before_accept() {
    let fixture = risk_fixture();
    let base = fixture.get("base");

    let reserve_limits_rejects = vectors(&fixture, "limits", "reserve_limits_reject");
    for vector in &reserve_limits_rejects {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let timestamp = vector
            .opt("unix_timestamp")
            .map(|v| v.as_u64())
            .unwrap_or(clock_from(base, None).unix_timestamp);
        let result = reserve_limits(&reserve, timestamp);
        assert_error(result, vector.get("expected"));
    }
    assert!(!reserve_limits_rejects.is_empty());

    let borrowable_rejects = vectors(&fixture, "limits", "borrowable_reject");
    for vector in &borrowable_rejects {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let timestamp = clock_from(base, vector.opt("clock")).unix_timestamp;
        let result = borrowable_liquidity_amount_outside_elevation_group(&reserve, timestamp);
        assert_error(result, vector.get("expected"));
    }
    assert!(!borrowable_rejects.is_empty());

    let check_rejects = vectors(&fixture, "limits", "check_reject");
    for vector in &check_rejects {
        let result = run_check(base, vector);
        assert_error(result, vector.get("expected"));
    }
    assert!(!check_rejects.is_empty());

    let reserve_limits_accepts = vectors(&fixture, "limits", "reserve_limits_accept");
    for vector in &reserve_limits_accepts {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let timestamp = vector
            .opt("unix_timestamp")
            .map(|v| v.as_u64())
            .unwrap_or(clock_from(base, None).unix_timestamp);
        let limits = reserve_limits(&reserve, timestamp)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_reserve_limits(&limits, vector.get("expected"));
    }
    assert!(!reserve_limits_accepts.is_empty());

    let borrowable_accepts = vectors(&fixture, "limits", "borrowable_accept");
    for vector in &borrowable_accepts {
        let reserve = reserve_from(base, vector.opt("reserve"));
        let timestamp = clock_from(base, vector.opt("clock")).unix_timestamp;
        let value = borrowable_liquidity_amount_outside_elevation_group(&reserve, timestamp)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
        assert_eq!(
            value,
            vector.get("expected_atoms").as_u64(),
            "{}",
            vector.get("id").as_str()
        );
    }
    assert!(!borrowable_accepts.is_empty());

    let check_accepts = vectors(&fixture, "limits", "check_accept");
    for vector in &check_accepts {
        run_check(base, vector)
            .unwrap_or_else(|error| panic!("{}: {error:?}", vector.get("id").as_str()));
    }
    assert!(!check_accepts.is_empty());
}
