//! Fixed public transaction vectors: compile, digest, decode and roundtrip.
//! Vectors contain public keys and public transaction messages only.

use std::fs;
use std::path::Path;

use base64::Engine as _;
use serde_json::Value;
use uniclaviger_data::shapes::AccountId;
use uniclaviger_data::write::*;
use uniclaviger_solana_tx::*;

fn load_vectors() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/transactions/vectors.json");
    let raw = fs::read_to_string(path).expect("read transaction vectors fixture");
    let value: Value = serde_json::from_str(&raw).expect("parse transaction vectors fixture");
    assert_eq!(value["schemaVersion"], 1);
    assert!(value["vectors"].as_array().is_some_and(|v| !v.is_empty()));
    value
}

fn lookup_tables(vector: &Value) -> Vec<LookupTable> {
    vector["lookup_tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|table| LookupTable {
            key: AccountId::new(table["key"].as_str().unwrap()),
            addresses: table["addresses"]
                .as_array()
                .unwrap()
                .iter()
                .map(|address| AccountId::new(address.as_str().unwrap()))
                .collect(),
        })
        .collect()
}

#[test]
fn fixed_legacy_and_v0_alt_vectors_compile_roundtrip_and_match_fixture() {
    let doc = load_vectors();
    for vector in doc["vectors"].as_array().unwrap() {
        let name = vector["name"].as_str().unwrap();
        let plan: TransactionPlan =
            serde_json::from_value(vector["plan"].clone()).expect("plan fixture decodes");
        let lookup_tables = lookup_tables(vector);
        let request = CompileRequest {
            plan,
            fee_payer: AccountId::new(vector["fee_payer"].as_str().unwrap()),
            recent_blockhash: vector["recent_blockhash"].as_str().unwrap().to_string(),
            lookup_tables: lookup_tables.clone(),
        };
        let outcome =
            CompilePositionTask::new().compile(&CompilePositionInput::Transaction(request.clone()));
        assert_eq!(
            outcome.terminal,
            compile_position_flow::State::Compiled,
            "{name}"
        );
        let message = outcome.message.expect("compiled message");
        let digest = outcome.message_digest.expect("compiled digest");
        let expected = vector["expected_message_base64"]
            .as_str()
            .expect("expected base64");
        assert_eq!(
            base64::engine::general_purpose::STANDARD.encode(message.bytes()),
            expected,
            "{name}: serialized message mismatch"
        );
        assert_eq!(
            digest.to_hex(),
            vector["expected_message_digest_hex"].as_str().unwrap(),
            "{name}: message digest mismatch"
        );
        assert_eq!(
            message.len(),
            vector["expected_message_len"].as_u64().unwrap() as usize,
            "{name}: message length mismatch"
        );

        let decoded = TransactionDecoder::new()
            .decode_message(&DecodeRequest {
                bytes: message.bytes().to_vec(),
                lookup_tables: lookup_tables.clone(),
            })
            .into_result()
            .expect("decode message");
        assert_eq!(decoded.message_digest, digest, "{name}");
        assert_eq!(
            decoded.fee_payer.as_str(),
            vector["fee_payer"].as_str().unwrap()
        );
        let expected_version = if lookup_tables.is_empty() {
            MessageVersion::Legacy
        } else {
            MessageVersion::V0
        };
        assert_eq!(decoded.version, expected_version, "{name}");

        let recompiled = CompilePositionTask::new().compile(&CompilePositionInput::Transaction(
            CompileRequest {
                plan: serde_json::from_value(vector["plan"].clone()).unwrap(),
                fee_payer: AccountId::new(vector["fee_payer"].as_str().unwrap()),
                recent_blockhash: vector["recent_blockhash"].as_str().unwrap().to_string(),
                lookup_tables,
            },
        ));
        assert_eq!(
            recompiled.message.unwrap(),
            message,
            "{name}: deterministic compile"
        );
    }
}

#[test]
fn fixed_vectors_do_not_contain_private_material() {
    let doc = load_vectors();
    let payload: Vec<Value> = doc["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|vector| {
            let mut value = vector.clone();
            if let Some(object) = value.as_object_mut() {
                object.remove("description");
                object.remove("name");
            }
            value
        })
        .collect();
    let rendered = serde_json::to_string(&payload)
        .unwrap()
        .to_ascii_lowercase();
    for forbidden in [
        "passphrase",
        "private key",
        "private_key",
        "begin encrypted private key",
        "begin private key",
        "secretkey",
        "seed phrase",
    ] {
        assert!(
            !rendered.contains(forbidden),
            "transaction fixture must not contain secret material marker {forbidden}"
        );
    }
}
