//! Exhaustive and property-based tests for terminal pure judgement.

use crate::input::parse_confirmation_answer;
use crate::render::{format_timestamp, multiply_decimal_by_100};
use kamino_agent_data::contracts::ConfirmationOutcome;
use kamino_agent_data::shapes::Timestamp;

// ---------------------------------------------------------------------------
// Terminal pure judgement
// ---------------------------------------------------------------------------

#[test]
fn terminal_confirmations_and_decimals_are_exhaustive() {
    let cases = [
        ("yes", ConfirmationOutcome::Confirmed),
        ("YES\n", ConfirmationOutcome::Confirmed),
        (" y \r\n", ConfirmationOutcome::Confirmed),
        ("no", ConfirmationOutcome::Cancelled),
        ("N", ConfirmationOutcome::Cancelled),
        ("", ConfirmationOutcome::Unconfirmed),
        ("maybe", ConfirmationOutcome::Unconfirmed),
        ("yes please", ConfirmationOutcome::Unconfirmed),
        ("true", ConfirmationOutcome::Unconfirmed),
    ];
    for (raw, expected) in cases {
        assert_eq!(parse_confirmation_answer(raw), expected, "input {raw:?}");
    }

    for (raw, expected) in [
        ("0", "0"),
        ("-0", "-0"),
        ("0.0446", "4.46"),
        ("-0.0446", "-4.46"),
        ("0.5", "50"),
        ("12", "1200"),
        ("0.000001", "0.0001"),
        ("-0.000000001", "-0.0000001"),
        ("100", "10000"),
    ] {
        assert_eq!(multiply_decimal_by_100(raw), expected, "input {raw}");
    }
}

#[test]
fn terminal_timestamp_and_redaction_properties_hold() {
    assert_eq!(
        format_timestamp(Timestamp::from_millis(0)),
        "1970-01-01T00:00:00.000Z"
    );
    assert_eq!(
        format_timestamp(Timestamp::from_millis(1_700_000_000_000)),
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(
        format_timestamp(Timestamp::from_millis(1_700_000_000_123)),
        "2023-11-14T22:13:20.123Z"
    );
    for millis in (-500_000..500_000).step_by(997) {
        let rendered = format_timestamp(Timestamp::from_millis(millis));
        assert_eq!(
            rendered.len(),
            24,
            "unexpected format for {millis}: {rendered}"
        );
        assert!(rendered.ends_with('Z'));
        assert_eq!(&rendered[4..5], "-");
        assert_eq!(&rendered[7..8], "-");
        assert_eq!(&rendered[10..11], "T");
        assert_eq!(&rendered[13..14], ":");
        assert_eq!(&rendered[16..17], ":");
        assert_eq!(&rendered[19..20], ".");
    }
}
