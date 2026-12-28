//! Tests for the in-memory one-time ephemeral event-account key pair.

use std::collections::BTreeSet;

use uniclaviger_data::write::{MAX_TRANSACTION_BYTES, WriteErrorCode};
use uniclaviger_openssl_signer::{
    generate_event_account_key, random_event_account_handle, sign_event_account_message,
    verify_message,
};

#[test]
fn ephemeral_event_key_generation_is_unique_memory_only_and_signs_exact_bytes() {
    let first = generate_event_account_key().unwrap();
    let second = generate_event_account_key().unwrap();
    assert_ne!(first.public_key(), second.public_key());
    assert!(first.public_key().bytes().iter().any(|byte| *byte != 0));

    let message = b"complete frozen Solana burn transaction message bytes";
    let signature = sign_event_account_message(&first, message).unwrap();
    assert_eq!(signature.bytes().len(), 64);
    verify_message(first.public_key(), message, &signature).unwrap();
    assert_eq!(
        verify_message(first.public_key(), b"other message", &signature),
        Err(WriteErrorCode::SignerDenied)
    );
    assert!(sign_event_account_message(&first, &[]).is_err());
    assert!(sign_event_account_message(&first, &vec![1u8; MAX_TRANSACTION_BYTES + 1]).is_err());

    first.wipe();
    second.wipe();
}

#[test]
fn event_account_handles_are_random_public_tokens() {
    let mut seen = BTreeSet::new();
    for _ in 0..16 {
        let handle = random_event_account_handle().unwrap();
        assert!(handle.starts_with("event-"));
        assert_eq!(handle.len(), 6 + 32);
        assert!(
            handle
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        );
        assert!(seen.insert(handle));
    }
}
