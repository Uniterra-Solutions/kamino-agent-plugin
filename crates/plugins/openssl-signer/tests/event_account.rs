//! Tests for the in-memory one-time ephemeral event-account key pair.

use std::collections::BTreeSet;

use uniclaviger_data::write::{MAX_TRANSACTION_BYTES, WriteErrorCode};
use uniclaviger_kernel::validate_machine;
use uniclaviger_openssl_signer::{
    EphemeralEventKey, GenerateEventKeyOutcome, GenerateEventKeyTask, GenerateHandleOutcome,
    GenerateHandleTask, generate_event_key_flow, generate_handle_flow, sign_event_account_message,
    verify_message,
};

fn generate_event_key() -> (EphemeralEventKey, uniclaviger_data::write::SignerPublicKey) {
    match GenerateEventKeyTask::new().generate() {
        GenerateEventKeyOutcome::Generated { key, public_key } => (key, public_key),
        other => panic!("unexpected generate event key outcome {other:?}"),
    }
}

#[test]
fn ephemeral_event_key_generation_is_unique_memory_only_and_signs_exact_bytes() {
    for (name, spec) in [
        ("generate_event_key_flow", &generate_event_key_flow::SPEC),
        ("generate_handle_flow", &generate_handle_flow::SPEC),
    ] {
        assert_eq!(validate_machine(spec), Ok(()), "{name} invalid");
        assert!(spec.open.is_empty(), "{name} uses open states");
    }
    assert_eq!(
        generate_event_key_flow::State::Requested.step(generate_event_key_flow::Event::Start),
        Some(generate_event_key_flow::State::Generating)
    );
    assert_eq!(
        generate_event_key_flow::State::Generating
            .step(generate_event_key_flow::Event::Generated),
        Some(generate_event_key_flow::State::Generated)
    );
    assert_eq!(
        generate_event_key_flow::State::Generating
            .step(generate_event_key_flow::Event::Unavailable),
        Some(generate_event_key_flow::State::Unavailable)
    );
    assert_eq!(
        generate_event_key_flow::State::Requested
            .step(generate_event_key_flow::Event::Generated),
        None
    );
    assert_eq!(
        generate_event_key_flow::State::Generating.step(generate_event_key_flow::Event::Start),
        None
    );
    assert_eq!(
        generate_handle_flow::State::Requested.step(generate_handle_flow::Event::Start),
        Some(generate_handle_flow::State::Generating)
    );
    assert_eq!(
        generate_handle_flow::State::Generating.step(generate_handle_flow::Event::Issued),
        Some(generate_handle_flow::State::Issued)
    );
    assert_eq!(
        generate_handle_flow::State::Generating.step(generate_handle_flow::Event::Unavailable),
        Some(generate_handle_flow::State::Unavailable)
    );
    assert_eq!(
        generate_handle_flow::State::Requested.step(generate_handle_flow::Event::Issued),
        None
    );
    assert_eq!(
        generate_handle_flow::State::Generating.step(generate_handle_flow::Event::Start),
        None
    );

    let (first, first_public) = generate_event_key();
    let (second, second_public) = generate_event_key();
    assert_ne!(first_public, second_public);
    assert!(first_public.bytes().iter().any(|byte| *byte != 0));

    let message = b"complete frozen Solana burn transaction message bytes";
    let signature = sign_event_account_message(&first, message).unwrap();
    assert_eq!(signature.bytes().len(), 64);
    verify_message(&first_public, message, &signature).unwrap();
    assert_eq!(
        verify_message(&first_public, b"other message", &signature),
        Err(WriteErrorCode::SignerDenied)
    );
    assert!(sign_event_account_message(&first, &[]).is_err());
    assert!(sign_event_account_message(&first, &vec![1u8; MAX_TRANSACTION_BYTES + 1]).is_err());

    drop(first);
    drop(second);
}

#[test]
fn event_account_handles_are_random_public_tokens() {
    let mut seen = BTreeSet::new();
    for _ in 0..16 {
        let handle = match GenerateHandleTask::new().generate() {
            GenerateHandleOutcome::Issued(handle) => handle,
            other => panic!("unexpected generate handle outcome {other:?}"),
        };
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
