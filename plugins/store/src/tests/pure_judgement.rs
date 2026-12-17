//! Exhaustive and property-based tests for store pure judgement.

use crate::encode_path_component;
use crate::setting::{ConfigDecodeError, decode_binding_config, encode_binding_config};
use crate::task::{ConditionalWritePlan, plan_conditional_write};
use kamino_agent_data::contracts::{BindingChange, ConditionalWriteProposal, WriteConflict};
use kamino_agent_data::shapes::*;

// ---------------------------------------------------------------------------
// Store pure judgement
// ---------------------------------------------------------------------------

#[test]
fn store_conditional_write_plan_is_exhaustive_and_sound() {
    let wallet_a = WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let wallet_b = WalletAddress::parse("8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH").unwrap();
    let bindings = [
        Binding::unbound(Revision(0)),
        Binding::unbound(Revision(1)),
        Binding::bound(Revision(0), wallet_a.clone()),
        Binding::bound(Revision(1), wallet_a.clone()),
        Binding::cleared(Revision(0)),
        Binding::cleared(Revision(2)),
    ];
    let changes = [
        BindingChange::Set(wallet_a.clone()),
        BindingChange::Set(wallet_b.clone()),
        BindingChange::Clear,
    ];
    let scope = Scope::new("config-pure", Network::MainnetBeta);
    for current in &bindings {
        for expected in [Revision(0), Revision(1), Revision(2)] {
            for change in &changes {
                let proposal = ConditionalWriteProposal {
                    scope: scope.clone(),
                    expected_revision: expected,
                    change: change.clone(),
                };
                let plan = plan_conditional_write(current, &proposal);
                if expected != current.revision {
                    assert_eq!(
                        plan,
                        ConditionalWritePlan::Conflict(WriteConflict {
                            expected,
                            actual: current.revision
                        })
                    );
                    continue;
                }
                match plan {
                    ConditionalWritePlan::NoOp(revision) => {
                        assert_eq!(revision, current.revision);
                        match change {
                            BindingChange::Set(wallet) => {
                                assert_eq!(current.wallet(), Some(wallet))
                            }
                            BindingChange::Clear => {
                                assert!(!matches!(current.state, BindingState::Bound(_)))
                            }
                        }
                    }
                    ConditionalWritePlan::Write(next) => {
                        assert_eq!(next.revision, current.revision.next());
                        match change {
                            BindingChange::Set(wallet) => {
                                assert_eq!(next.wallet(), Some(wallet))
                            }
                            BindingChange::Clear => {
                                assert_eq!(next.state, BindingState::Cleared)
                            }
                        }
                    }
                    ConditionalWritePlan::Conflict(_) => panic!("revisions matched"),
                }
            }
        }
    }
}

#[test]
fn store_path_component_encoding_never_escapes_or_repeats_separators() {
    let mut seed = 0xabcd_u64;
    for _ in 0..5_000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let len = (seed % 24) as usize;
        let mut raw = String::new();
        for index in 0..len {
            let byte = ((seed >> ((index % 8) * 8)) & 0xFF) as u8;
            raw.push(char::from(byte));
            if byte == b'/' || byte == b'.' || byte == b'%' {
                // Ensure interesting path-like inputs appear frequently.
            }
        }
        for candidate in [
            raw,
            "/".to_string(),
            "..".to_string(),
            "a/b".to_string(),
            String::new(),
        ] {
            let encoded = encode_path_component(&candidate);
            assert!(!encoded.is_empty());
            assert!(!encoded.contains('/'));
            assert!(!encoded.contains('.'));
            assert!(!encoded.contains(std::path::MAIN_SEPARATOR));
            assert!(
                encoded
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '%')
            );
        }
    }
}

#[test]
fn setting_codec_round_trips_every_binding_and_rejects_malformed_bytes() {
    let wallet = WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let scope = Scope::new("config-codec", Network::MainnetBeta);
    let other_scope = Scope::new("config-other", Network::MainnetBeta);
    let bindings = [
        Binding::unbound(Revision::INITIAL),
        Binding::bound(Revision(1), wallet.clone()),
        Binding::cleared(Revision(2)),
    ];

    for binding in &bindings {
        let bytes = encode_binding_config(&scope, binding).unwrap();
        assert_eq!(decode_binding_config(&scope, &bytes).unwrap(), *binding);
        assert_eq!(
            decode_binding_config(&other_scope, &bytes).unwrap_err(),
            ConfigDecodeError::Corrupt
        );

        let text = String::from_utf8(bytes.clone()).unwrap();
        let wrong_version = text.replace("binding-config/v1", "binding-config/v999");
        assert_eq!(
            decode_binding_config(&scope, wrong_version.as_bytes()).unwrap_err(),
            ConfigDecodeError::InvalidVersion
        );

        let truncated = &bytes[..bytes.len() - 2];
        assert_eq!(
            decode_binding_config(&scope, truncated).unwrap_err(),
            ConfigDecodeError::Corrupt
        );
    }

    for malformed in [
        b"".as_slice(),
        b"not json",
        b"{}",
        b"{\"config_version\": 1}",
        b"{\"config_version\": \"binding-config/v1\"}",
    ] {
        assert_eq!(
            decode_binding_config(&scope, malformed).unwrap_err(),
            ConfigDecodeError::Corrupt
        );
    }
    assert_eq!(
        decode_binding_config(&scope, b"{\"config_version\": \"binding-config/v999\"}")
            .unwrap_err(),
        ConfigDecodeError::InvalidVersion
    );
}
