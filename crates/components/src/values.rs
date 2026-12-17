//! Pure predicates over exact decimal text and slot ranges.

use kamino_agent_data::shapes::{ExactDecimal, Slot, SlotRange};

/// Whether an exact decimal text represents zero (including negative zero).
pub fn exact_decimal_is_zero(value: &ExactDecimal) -> bool {
    value
        .as_str()
        .trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
}

/// Whether an exact decimal text is strictly negative (negative zero is not).
pub fn exact_decimal_is_negative(value: &ExactDecimal) -> bool {
    value.as_str().starts_with('-') && !exact_decimal_is_zero(value)
}

/// Whether a slot falls inside an inclusive-or-open reported slot range.
pub fn slot_range_matches(range: &SlotRange, slot: Slot) -> bool {
    range.min.is_none_or(|min| slot >= min) && range.max.is_none_or(|max| slot <= max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_decimal_zero_and_negative_predicates() {
        let zero = ExactDecimal::parse("0").unwrap();
        let negative_zero = ExactDecimal::parse("-0").unwrap();
        let negative = ExactDecimal::parse("-0.0446").unwrap();
        let positive = ExactDecimal::parse("0.5").unwrap();
        assert!(exact_decimal_is_zero(&zero));
        assert!(exact_decimal_is_zero(&negative_zero));
        assert!(!exact_decimal_is_zero(&negative));
        assert!(!exact_decimal_is_negative(&zero));
        assert!(!exact_decimal_is_negative(&negative_zero));
        assert!(exact_decimal_is_negative(&negative));
        assert!(!exact_decimal_is_negative(&positive));
    }

    #[test]
    fn slot_range_matches_open_and_closed_bounds() {
        let range = SlotRange::new(Some(Slot(10)), Some(Slot(20)));
        assert!(!slot_range_matches(&range, Slot(9)));
        assert!(slot_range_matches(&range, Slot(10)));
        assert!(slot_range_matches(&range, Slot(20)));
        assert!(!slot_range_matches(&range, Slot(21)));
        let open = SlotRange::new(None, None);
        assert!(slot_range_matches(&open, Slot(42)));
        let from = SlotRange::new(Some(Slot(5)), None);
        assert!(slot_range_matches(&from, Slot(5)));
        let up_to = SlotRange::new(None, Some(Slot(5)));
        assert!(slot_range_matches(&up_to, Slot(5)));
        assert!(!slot_range_matches(&up_to, Slot(6)));
    }
}
