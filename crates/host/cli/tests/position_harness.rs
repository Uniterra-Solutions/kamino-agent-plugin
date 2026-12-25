//! T05 offline doubles and independent wire-inspector harness.
//!
//! Negative cases come first: undeclared/exhausted/extra RPC calls, forbidden
//! portfolio/metrics ports, wrong signer modes, bare messages, wrong signers,
//! mutated accounts/data/lookups and trailing bytes are all rejected. Positive
//! evidence then shows both read and transaction transports share one fixed
//! script/endpoint, a real runtime-key v0 transaction is independently decoded,
//! and a temp store root is shared across two OS processes.

mod position_support;

use std::collections::BTreeMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use base64::Engine as _;
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::SignMessageRequest;
use kamino_agent_data::write::*;
use kamino_agent_host::{Host, HostClock, HostConfig, HostSleeper, WriteHostRequest};
use kamino_agent_plugin_klend::{KlendAccountSource, ScanPage};
use kamino_agent_plugin_metrics::{
    HttpRequest as MetricsRequest, HttpTransport as _, MetricsSource as _,
};
use kamino_agent_plugin_portfolio::{
    HttpRequest as PortfolioRequest, HttpTransport as _, PortfolioConfig,
};
use kamino_agent_plugin_rpc::{RpcCallRequest, RpcQuery, RpcResultClass, RpcTask, RpcTransport};
use kamino_agent_plugin_solana_tx::{
    AssembleRequest, CompileRequest, LookupTable, TransactionAssembler, TransactionCompiler,
};
use kamino_agent_plugin_store::{LocalStore, StoreReadTask, StoreWriteTask};
use kamino_agent_plugin_terminal::WriteConfirmationAnswer;
use kamino_agent_plugin_tx_submit::{
    Commitment, RpcHttpRequest as TxRequest, SendOutcome, SignatureStatus, SolanaRpcTransport,
    TxSubmitConfig, TxSubmitTask,
};
use serde_json::{Value, json};

use position_support::clock::deterministic_nonce;
use position_support::wire;
use position_support::*;

fn catch_panic_text(run: impl FnOnce()) -> String {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(()) => panic!("expected immediate panic for undeclared/forbidden call"),
        Err(payload) => {
            if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_string()
            } else if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else {
                "non-string panic payload".to_string()
            }
        }
    }
}

fn wire_fixture() -> (Value, Vec<u8>, Vec<u8>, Vec<WireLookupTable>) {
    let path = fixture_path("transactions/position-wire.json");
    let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let vector = root["vectors"][0].clone();
    let message_bytes = base64::engine::general_purpose::STANDARD
        .decode(vector["messageBase64"].as_str().unwrap())
        .unwrap();
    let signed_bytes = base64::engine::general_purpose::STANDARD
        .decode(vector["signedEnvelopeBase64"].as_str().unwrap())
        .unwrap();
    let mut tables = Vec::new();
    for table in vector["lookupTables"].as_array().unwrap() {
        let key = wire::pubkey_bytes(table["key"].as_str().unwrap()).unwrap();
        let addresses = table["addresses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|address| wire::pubkey_bytes(address.as_str().unwrap()).unwrap())
            .collect();
        tables.push(WireLookupTable { key, addresses });
    }
    (vector, message_bytes, signed_bytes, tables)
}

fn fixture_wire_check(inspected: &InspectedTransaction, vector: &Value) -> Result<(), String> {
    let expected_version = vector["version"].as_str().unwrap();
    let actual_version = match inspected.message.version {
        WireVersion::Legacy => "legacy",
        WireVersion::V0 => "v0",
    };
    if actual_version != expected_version {
        return Err(format!(
            "version mismatch: {actual_version} != {expected_version}"
        ));
    }
    let header = &inspected.message.header;
    if header.num_required_signatures
        != vector["header"]["numRequiredSignatures"].as_u64().unwrap() as u8
        || header.num_readonly_signed_accounts
            != vector["header"]["numReadonlySignedAccounts"]
                .as_u64()
                .unwrap() as u8
        || header.num_readonly_unsigned_accounts
            != vector["header"]["numReadonlyUnsignedAccounts"]
                .as_u64()
                .unwrap() as u8
    {
        return Err("header mismatch".to_string());
    }
    let expected_keys: Vec<String> = vector["accountKeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    let actual_keys: Vec<String> = inspected
        .message
        .account_keys
        .iter()
        .map(wire::pubkey_base58)
        .collect();
    if actual_keys != expected_keys {
        return Err(format!(
            "account keys mismatch: {actual_keys:?} != {expected_keys:?}"
        ));
    }
    if inspected.recent_blockhash_base58() != vector["recentBlockhash"].as_str().unwrap() {
        return Err("recent blockhash mismatch".to_string());
    }
    let expected_instructions = vector["instructions"].as_array().unwrap();
    if inspected.message.instructions.len() != expected_instructions.len() {
        return Err(format!(
            "instruction count mismatch: {} != {}",
            inspected.message.instructions.len(),
            expected_instructions.len()
        ));
    }
    for (index, (actual, expected)) in inspected
        .message
        .instructions
        .iter()
        .zip(expected_instructions)
        .enumerate()
    {
        let program = wire::pubkey_base58(
            inspected
                .program_id_at(actual.program_id_index)
                .map_err(|error| format!("instruction {index} program: {error}"))?,
        );
        if program != expected["programId"].as_str().unwrap() {
            return Err(format!("instruction {index} program mismatch"));
        }
        let expected_indexes: Vec<u8> = expected["accountsIndexes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        if actual.accounts != expected_indexes {
            return Err(format!("instruction {index} account indexes mismatch"));
        }
        let resolved: Vec<String> = actual
            .accounts
            .iter()
            .map(|account_index| {
                inspected
                    .account_at(*account_index)
                    .map(wire::pubkey_base58)
                    .map_err(|error| format!("instruction {index} account: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let expected_accounts: Vec<String> = expected["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        if resolved != expected_accounts {
            return Err(format!(
                "instruction {index} resolved accounts mismatch: {resolved:?} != {expected_accounts:?}"
            ));
        }
        let expected_data: Vec<u8> = expected["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        if actual.data != expected_data {
            return Err(format!(
                "instruction {index} data mismatch: {:?} != {expected_data:?}",
                actual.data
            ));
        }
    }
    let expected_lookups = vector["lookups"].as_array().unwrap();
    if inspected.message.lookups.len() != expected_lookups.len() {
        return Err("lookup count mismatch".to_string());
    }
    for (actual, expected) in inspected.message.lookups.iter().zip(expected_lookups) {
        if wire::pubkey_base58(&actual.account_key) != expected["table"].as_str().unwrap() {
            return Err("lookup table key mismatch".to_string());
        }
        let writable: Vec<u8> = expected["writableIndexes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        let readonly: Vec<u8> = expected["readonlyIndexes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect();
        if actual.writable_indexes != writable || actual.readonly_indexes != readonly {
            return Err("lookup indexes mismatch".to_string());
        }
    }
    Ok(())
}

// ------------------------- negative cases first -------------------------

#[test]
fn scripted_rpc_rejects_undeclared_exhausted_wrong_endpoint_and_extra_calls() {
    let rpc = ScriptedRpc::empty("https://rpc.position-harness.invalid/rpc");
    let read = rpc.read_transport();
    let unscripted = catch_panic_text(|| {
        let _ = read.post(&kamino_agent_plugin_rpc::RpcHttpRequest {
            url: rpc.endpoint().to_string(),
            body: json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getProgramAccounts",
                "params": [],
            })
            .to_string(),
        });
    });
    assert!(
        unscripted.contains("unscripted RPC call"),
        "unexpected panic text: {unscripted}"
    );
    assert_eq!(
        rpc.call_count(),
        1,
        "attempted call is traced before failing"
    );

    let rpc = ScriptedRpc::empty("https://rpc.position-harness.invalid/rpc");
    rpc.push_http_json("getBlockHeight", 200, json!(900));
    let tx = rpc.tx_transport();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getBlockHeight",
        "params": [],
    })
    .to_string();
    let first = tx
        .post(&TxRequest {
            url: rpc.endpoint().to_string(),
            body: body.clone(),
        })
        .expect("declared response");
    assert_eq!(first.status, 200);
    let extra = catch_panic_text(|| {
        let _ = tx.post(&TxRequest {
            url: rpc.endpoint().to_string(),
            body,
        });
    });
    assert!(
        extra.contains("unexpected extra RPC call"),
        "unexpected panic text: {extra}"
    );

    let rpc = ScriptedRpc::empty("https://rpc.position-harness.invalid/rpc");
    rpc.push_http_json("getBlockHeight", 200, json!(900));
    let tx = rpc.tx_transport();
    let wrong_endpoint = catch_panic_text(|| {
        let _ = tx.post(&TxRequest {
            url: "https://other.invalid/rpc".to_string(),
            body: json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getBlockHeight",
                "params": [],
            })
            .to_string(),
        });
    });
    assert!(
        wrong_endpoint.contains("unexpected RPC endpoint"),
        "unexpected panic text: {wrong_endpoint}"
    );

    // Declared failures are returned as typed outcomes rather than panicking.
    let rpc = ScriptedRpc::empty("https://rpc.position-harness.invalid/rpc");
    rpc.push_transport_error("getBlockHeight", ScriptResponse::TransportTimeout);
    rpc.push_transport_error("getBlockHeight", ScriptResponse::TransportConnectionReset);
    rpc.push_rpc_error("getBlockHeight", -32009, "node overloaded");
    let tx = rpc.tx_transport();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getBlockHeight",
        "params": [],
    })
    .to_string();
    assert_eq!(
        tx.post(&TxRequest {
            url: rpc.endpoint().to_string(),
            body: body.clone(),
        })
        .unwrap_err(),
        kamino_agent_plugin_tx_submit::RpcTransportError::Timeout
    );
    assert_eq!(
        tx.post(&TxRequest {
            url: rpc.endpoint().to_string(),
            body: body.clone(),
        })
        .unwrap_err(),
        kamino_agent_plugin_tx_submit::RpcTransportError::ConnectionReset
    );
    let error = tx
        .post(&TxRequest {
            url: rpc.endpoint().to_string(),
            body,
        })
        .expect("scripted JSON-RPC error is an HTTP response");
    assert_eq!(error.status, 200);
    let parsed: Value = serde_json::from_str(&error.body).unwrap();
    assert_eq!(parsed["error"]["code"], -32009);
}

#[test]
fn forbidden_portfolio_and_metrics_ports_fail_immediately() {
    let portfolio = ForbiddenPortfolioTransport::new();
    let message = catch_panic_text(|| {
        let _ = portfolio.send(&PortfolioRequest::get(
            "https://api.kamino.finance/portfolio/x",
        ));
    });
    assert!(message.contains("portfolio transport is disabled"));
    assert_eq!(portfolio.calls(), 1);
    ForbiddenPortfolioTransport::new().assert_no_calls();

    let metrics = ForbiddenMetricsTransport::new();
    let message = catch_panic_text(|| {
        let _ = metrics.send(&MetricsRequest::get("https://api.kamino.finance/x"));
    });
    assert!(message.contains("metrics transport is disabled"));
    assert_eq!(metrics.calls(), 1);
    ForbiddenMetricsTransport::new().assert_no_calls();

    let source = ForbiddenMetricsSource::new();
    let wallet = WalletAddress::parse(VECTOR_WALLET).unwrap();
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet,
        EquityKind::Lending,
        MARKET_7U3,
        OBLIGATION_7U3,
    );
    let field = FieldId::new("supply_apy");
    let message = catch_panic_text(|| {
        let _ = source.lookup(&key, &field);
    });
    assert!(message.contains("metrics source is disabled"));
    assert_eq!(source.calls(), 1);
    ForbiddenMetricsSource::new().assert_no_calls();
}

#[test]
fn scripted_klend_source_rejects_undeclared_reads_and_serves_declared_ones() {
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let (accounts, obligations) = adapt_klend_fixture("existing-7u3.json", &wallet, false);
    let query = kamino_agent_plugin_klend::AccountScanQuery {
        program_id: AccountId::new(KLEND_PROGRAM_ID),
        filters: Vec::new(),
        cursor: None,
    };

    let mut undeclared = ScriptedKlendSource::new(accounts.clone());
    let scan_panic = catch_panic_text(|| {
        let _ = undeclared.scan_program_accounts(&query);
    });
    assert!(scan_panic.contains("unscripted KLend scan_program_accounts"));
    let account_panic = catch_panic_text(|| {
        let _ = undeclared.get_account(&AccountId::new("11111111111111111111111111111111"));
    });
    assert!(account_panic.contains("undeclared KLend get_account"));

    let mut declared = ScriptedKlendSource::new(accounts).with_page(page_with(obligations));
    let page = declared.scan_program_accounts(&query);
    match page {
        ScanPage::Page {
            accounts,
            next_cursor,
            context_slot,
        } => {
            assert_eq!(accounts.len(), 1);
            assert_eq!(next_cursor, None);
            assert_eq!(context_slot, Some(Slot(FIXED_SLOT)));
        }
        other => panic!("unexpected scan page: {other:?}"),
    }
    match declared.get_account(&AccountId::new(OBLIGATION_7U3)) {
        kamino_agent_plugin_klend::AccountResponse::Found(account) => {
            assert_eq!(&account.data[64..96], &wallet.bytes());
        }
        other => panic!("expected declared obligation account, got {other:?}"),
    }
    assert_eq!(declared.calls().borrow().len(), 2);
}

#[test]
fn wire_inspector_rejects_bare_wrong_signer_and_mutated_wire_bytes() {
    let (vector, message_bytes, signed_bytes, tables) = wire_fixture();
    let dummy_signature = bytes_from_hex(vector["dummySignatureHex"].as_str().unwrap());

    // Bare v0 message passed where a signed transaction is required.
    assert_eq!(
        inspect_transaction(&message_bytes, &tables).unwrap_err(),
        WireError::MissingSignature
    );
    // Zero signature count and multiple signatures are rejected.
    assert_eq!(
        inspect_transaction(&[&[0u8][..], &message_bytes].concat(), &tables).unwrap_err(),
        WireError::MissingSignature
    );
    let two_signatures =
        wire::encode_signed_transaction(&message_bytes, &[dummy_signature, dummy_signature])
            .unwrap();
    assert_eq!(
        inspect_transaction(&two_signatures, &tables).unwrap_err(),
        WireError::UnsupportedSignatureCount(2)
    );
    // Noncanonical shortvec signature count: 1 encoded with a trailing zero.
    let mut noncanonical_sig = vec![0x81, 0x00];
    noncanonical_sig.extend_from_slice(&dummy_signature);
    noncanonical_sig.extend_from_slice(&message_bytes);
    assert_eq!(
        inspect_transaction(&noncanonical_sig, &tables).unwrap_err(),
        WireError::ShortvecNonCanonical
    );
    // Trailing byte after the whole message.
    let mut trailing = signed_bytes.clone();
    trailing.push(0xaa);
    assert_eq!(
        inspect_transaction(&trailing, &tables).unwrap_err(),
        WireError::TrailingBytes(1)
    );
    // Truncated transaction.
    assert_eq!(
        inspect_transaction(&signed_bytes[..signed_bytes.len() - 1], &tables).unwrap_err(),
        WireError::Truncated
    );

    // Wrong version prefix.
    let mut bad_version = message_bytes.clone();
    bad_version[0] = 0x81;
    let mut bad_version_envelope = vec![1u8];
    bad_version_envelope.extend_from_slice(&dummy_signature);
    bad_version_envelope.extend_from_slice(&bad_version);
    assert_eq!(
        inspect_transaction(&bad_version_envelope, &tables).unwrap_err(),
        WireError::UnsupportedVersion(0x81)
    );

    // Noncanonical key-count shortvec inside the v0 message.
    let mut noncanonical_keys = Vec::new();
    noncanonical_keys.extend_from_slice(&message_bytes[..4]);
    noncanonical_keys.extend_from_slice(&[0x84, 0x00]);
    noncanonical_keys.extend_from_slice(&message_bytes[5..]);
    let mut envelope = vec![1u8];
    envelope.extend_from_slice(&dummy_signature);
    envelope.extend_from_slice(&noncanonical_keys);
    assert_eq!(
        inspect_transaction(&envelope, &tables).unwrap_err(),
        WireError::ShortvecNonCanonical
    );

    // Parsed fixture message and structural mutations.
    let inspected_message = inspect_message(&message_bytes, &tables).unwrap();
    let message = inspected_message.message.clone();
    let signed = inspect_transaction(&signed_bytes, &tables).unwrap();
    assert_eq!(signed.signatures[0], dummy_signature);

    // Wrong signer / wrong signature.
    assert_eq!(
        signed
            .verify_signature(&RuntimeKey::generate().public_key_bytes())
            .unwrap_err(),
        WireError::WrongSigner
    );
    let fixture_payer = wire::pubkey_bytes(unwrap_key(&vector, "accountKeys", 0)).unwrap();
    assert_eq!(
        signed.verify_signature(&fixture_payer).unwrap_err(),
        WireError::InvalidSignature
    );
    let runtime = RuntimeKey::generate();
    let mut runtime_message = message.clone();
    runtime_message.account_keys[0] = runtime.public_key_bytes();
    let runtime_bytes = runtime_message.encode().unwrap();
    let wrong_sig = runtime.sign(b"different message bytes");
    let wrong_envelope = wire::encode_signed_transaction(&runtime_bytes, &[wrong_sig]).unwrap();
    let wrong_tx = inspect_transaction(&wrong_envelope, &tables).unwrap();
    assert_eq!(
        wrong_tx
            .verify_signature(&runtime.public_key_bytes())
            .unwrap_err(),
        WireError::InvalidSignature
    );

    // Program index out of range / fee payer used as program.
    let mut bad_program = message.clone();
    bad_program.instructions[0].program_id_index = 0;
    let err = inspect_transaction(
        &wire::encode_signed_transaction(&bad_program.encode().unwrap(), &[dummy_signature])
            .unwrap(),
        &tables,
    )
    .unwrap_err();
    assert_eq!(err, WireError::ProgramIsFeePayer);
    bad_program.instructions[0].program_id_index = 250;
    let err = inspect_transaction(
        &wire::encode_signed_transaction(&bad_program.encode().unwrap(), &[dummy_signature])
            .unwrap(),
        &tables,
    )
    .unwrap_err();
    assert_eq!(err, WireError::ProgramIndexOutOfRange);

    // Account index out of range.
    let mut bad_account = message.clone();
    bad_account.instructions[1].accounts[0] = 250;
    let err = inspect_transaction(
        &wire::encode_signed_transaction(&bad_account.encode().unwrap(), &[dummy_signature])
            .unwrap(),
        &tables,
    )
    .unwrap_err();
    assert_eq!(err, WireError::AccountIndexOutOfRange);

    // Lookup table missing / index out of range / duplicate table.
    let err = inspect_transaction(&signed_bytes, &[]).unwrap_err();
    assert_eq!(err, WireError::LookupTableMissing);
    let mut bad_lookup = message.clone();
    bad_lookup.lookups[0].readonly_indexes = vec![9];
    let err = inspect_transaction(
        &wire::encode_signed_transaction(&bad_lookup.encode().unwrap(), &[dummy_signature])
            .unwrap(),
        &tables,
    )
    .unwrap_err();
    assert_eq!(err, WireError::LookupIndexOutOfRange);
    let mut duplicate_tables = tables.clone();
    duplicate_tables.push(tables[0].clone());
    assert_eq!(
        inspect_transaction(&signed_bytes, &duplicate_tables).unwrap_err(),
        WireError::DuplicateLookupTable
    );

    // Mutated data is decoded and caught by the independent fixture check.
    let mut bad_data = message.clone();
    bad_data.instructions[1].data = vec![9, 8, 6];
    let mut bad_data_tx = inspect_transaction(
        &wire::encode_signed_transaction(&bad_data.encode().unwrap(), &[dummy_signature]).unwrap(),
        &tables,
    )
    .unwrap();
    assert!(fixture_wire_check(&bad_data_tx, &vector).is_err());
    // Extra instruction/call is caught by the expected instruction count.
    let mut extra_instruction = message.clone();
    extra_instruction
        .instructions
        .push(message.instructions[0].clone());
    let extra_tx = inspect_transaction(
        &wire::encode_signed_transaction(&extra_instruction.encode().unwrap(), &[dummy_signature])
            .unwrap(),
        &tables,
    )
    .unwrap();
    assert_eq!(
        extra_tx.assert_instruction_count(3).unwrap_err(),
        WireError::InstructionCountMismatch {
            expected: 3,
            actual: 4
        }
    );
    assert!(fixture_wire_check(&extra_tx, &vector).is_err());
    let _ = &mut bad_data_tx;
}

fn bytes_from_hex(text: &str) -> [u8; 64] {
    let bytes = wire::from_hex(text).expect("fixture hex");
    bytes.try_into().expect("64-byte dummy signature")
}

fn unwrap_key<'a>(vector: &'a Value, field: &str, index: usize) -> &'a str {
    vector[field].as_array().unwrap()[index].as_str().unwrap()
}

/// Independent SHA-256 digest calculation for the offline sign-request positive
/// case, so the harness never calls the production `prepare_sign_request`
/// helper directly.
fn sha256_digest(message: &[u8]) -> MessageDigest {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (message.len() as u64).wrapping_mul(8);
    let mut padded = message.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for (index, word) in chunk.chunks_exact(4).enumerate() {
            schedule[index] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h].into_iter()) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    MessageDigest::from_bytes(digest)
}

#[test]
fn fake_signer_catches_wrong_identity_wrong_key_and_wrong_signature_modes() {
    let root = TempRoot::new("signer-neg");
    let key = RuntimeKey::generate();
    let signature_key = key.clone();
    let server = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let client = client_for(server.socket_path());
    let identity = client.get_identity().expect("identity");
    assert_eq!(
        identity.signer_public_key().bytes(),
        signature_key.public_key_bytes()
    );
    let message = b"exact unsigned message bytes";
    assert_eq!(
        sha256_digest(message).to_hex(),
        "688dbb2ce45416fed9c9a390aa8cd6ded5d52916b2f363bb3bb4a0a7c61bdeac"
    );
    let request = SignMessageRequest::new(
        RequestId("req-position-signer".to_string()),
        message.to_vec(),
        sha256_digest(message),
        Network::MainnetBeta,
        "position-harness",
    )
    .unwrap();
    let signed = client
        .sign_message_expecting(&signature_key.signer_public_key(), &request)
        .expect("normal signature");
    verify_ed25519(
        &signature_key.public_key_bytes(),
        request.message_bytes(),
        &signed.signature().bytes(),
    )
    .expect("normal signature verifies locally");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request_text = requests[0].to_string();
    for forbidden in ["passphrase", "PRIVATE KEY", "key_path", "control"] {
        assert!(!request_text.contains(forbidden));
    }

    let wrong_signed_key = FakeSignerServer::start_named(
        root.path(),
        "wrong-signed-key.sock",
        RuntimeKey::generate(),
        SignerMode::WrongSignedKey,
    );
    let wrong_client = client_for(wrong_signed_key.socket_path());
    let wrong_identity = wrong_client.get_identity().unwrap();
    assert_ne!(
        wrong_identity.signer_public_key().bytes(),
        signature_key.public_key_bytes()
    );
    let wrong_signed = wrong_client
        .sign_message(&request)
        .expect("raw wrong-key response");
    assert_ne!(
        wrong_signed.signer_public_key().bytes(),
        wrong_identity.signer_public_key().bytes(),
        "signed response key differs from the reported identity key"
    );
    // A caller expecting the wallet key rejects the other signer.
    let expected_wallet = SignerPublicKey::from_bytes(signature_key.public_key_bytes());
    assert_eq!(
        wrong_client
            .sign_message_expecting(&expected_wallet, &request)
            .unwrap_err(),
        WriteErrorCode::SignerIdentityMismatch
    );

    let wrong_identity = FakeSignerServer::start_named(
        root.path(),
        "wrong-identity.sock",
        RuntimeKey::generate(),
        SignerMode::WrongIdentityKey,
    );
    let wrong_identity_client = client_for(wrong_identity.socket_path());
    let reported = wrong_identity_client.get_identity().unwrap();
    assert_ne!(
        reported.signer_public_key().bytes(),
        wrong_identity.wallet().bytes(),
        "identity mode reports a different key than the wallet"
    );

    let wrong_signature = FakeSignerServer::start_named(
        root.path(),
        "wrong-signature.sock",
        RuntimeKey::generate(),
        SignerMode::WrongSignature,
    );
    let wrong_signature_client = client_for(wrong_signature.socket_path());
    let wrong_signed = wrong_signature_client
        .sign_message_expecting(
            &SignerPublicKey::from_bytes(wrong_signature.wallet().bytes()),
            &request,
        )
        .expect("protocol response");
    assert!(
        verify_ed25519(
            &wrong_signature.wallet().bytes(),
            request.message_bytes(),
            &wrong_signed.signature().bytes(),
        )
        .is_err(),
        "wrong signed bytes must fail local verification"
    );

    for (name, mode, expected) in [
        (
            "locked.sock",
            SignerMode::Locked,
            WriteErrorCode::SignerLocked,
        ),
        (
            "denied.sock",
            SignerMode::Denied,
            WriteErrorCode::SignerDenied,
        ),
    ] {
        let server = FakeSignerServer::start_named(root.path(), name, RuntimeKey::generate(), mode);
        let client = client_for(server.socket_path());
        assert_eq!(client.sign_message(&request).unwrap_err(), expected);
        assert_eq!(server.sign_calls(), 1, "one denied sign request recorded");
    }

    // Unknown frame kind is rejected and counted.
    let normal = FakeSignerServer::start_named(
        root.path(),
        "unknown-frame.sock",
        RuntimeKey::generate(),
        SignerMode::Normal,
    );
    {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(normal.path()).unwrap();
        let payload_len: u32 = 3 + 0;
        stream.write_all(&payload_len.to_be_bytes()).unwrap();
        stream.write_all(&1u16.to_be_bytes()).unwrap();
        stream.write_all(&[99u8]).unwrap();
        stream.flush().unwrap();
        let mut response = [0u8; 4];
        std::io::Read::read_exact(&mut stream, &mut response).unwrap();
    }
    // The server loop processes asynchronously; wait briefly by polling.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while normal.unknown_frames() == 0 && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert_eq!(normal.unknown_frames(), 1);
}

#[test]
fn missing_signer_socket_is_never_created_and_zero_contact_is_asserted() {
    let root = TempRoot::new("signer-none");
    let key = RuntimeKey::generate();
    let server = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    server.assert_zero_contact();
    let missing = missing_socket_path(root.path());
    assert!(!root.socket_path("missing-sign.sock").exists());
    let client = client_for(missing);
    assert_eq!(
        client.get_identity().unwrap_err(),
        WriteErrorCode::SignerUnavailable
    );
    assert!(!root.socket_path("missing-sign.sock").exists());
}

#[test]
fn fixed_clock_sleeper_slot_hash_nonce_and_rpc_metadata_are_deterministic() {
    let clock = TestClock::standard();
    assert_eq!(clock.now().as_millis(), FIXED_NOW_MILLIS);
    assert_eq!(clock.now().as_millis(), FIXED_NOW_MILLIS);
    let stepping = TestClock::stepping(FIXED_NOW_MILLIS, 1_000);
    assert_eq!(stepping.now().as_millis(), FIXED_NOW_MILLIS);
    assert_eq!(stepping.now().as_millis(), FIXED_NOW_MILLIS + 1_000);
    let scripted = TestClock::scripted([10, 20]);
    assert_eq!(scripted.now().as_millis(), 10);
    assert_eq!(scripted.now().as_millis(), 20);
    let beyond = catch_panic_text(|| {
        let _ = scripted.now();
    });
    assert!(beyond.contains("scripted clock read beyond declared times"));
    let advance = TestClock::standard();
    advance.advance_millis(PREVIEW_TTL_MILLIS);
    assert_eq!(
        advance.now().as_millis(),
        FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS
    );

    let sleeper = RecordingSleeper::new();
    sleeper.sleep(Duration::from_secs(2));
    sleeper.sleep(Duration::from_millis(50));
    assert_eq!(sleeper.count(), 2);
    assert_eq!(sleeper.total(), Duration::from_millis(2_050));
    assert_eq!(
        sleeper.sleeps(),
        vec![Duration::from_secs(2), Duration::from_millis(50)]
    );
    sleeper.clear();
    assert_eq!(sleeper.count(), 0);

    assert_eq!(deterministic_nonce(1), FIXED_NONCE);
    assert_eq!(deterministic_nonce(2), "00000000000000000000000000000002");
    let fixture = ScriptedRpc::from_fixture();
    let metadata = fixture.metadata();
    assert_eq!(metadata.slot, FIXED_SLOT);
    assert_eq!(metadata.blockhash, FIXED_BLOCKHASH);
    assert_eq!(
        metadata.last_valid_block_height,
        FIXED_LAST_VALID_BLOCK_HEIGHT
    );
    assert_eq!(metadata.block_height, FIXED_BLOCK_HEIGHT);
    assert_eq!(metadata.genesis_hash, FIXED_GENESIS_HASH);
}

// ------------------------- positive evidence -------------------------

#[test]
fn offline_fixtures_are_secret_free_and_runtime_keys_are_ephemeral() {
    for relative in [
        "rpc/position-script.json",
        "transactions/position-wire.json",
    ] {
        let text = fs::read_to_string(fixture_path(relative)).unwrap();
        for token in [
            "PRIVATE KEY",
            "BEGIN ENCRYPTED PRIVATE KEY",
            "passphrase",
            "secretKey",
            "seed_phrase",
            "mnemonic",
        ] {
            assert!(!text.contains(token), "{relative} must not contain {token}");
        }
    }
    for relative in [
        "klend/collateral/existing-7u3.json",
        "klend/collateral/existing-btu.json",
        "klend/collateral/no-obligation-7u3.json",
        "klend/collateral/user-metadata.json",
        "klend/collateral/rounding-vectors.json",
        "klend/collateral/pda-vectors.json",
        "transactions/vectors.json",
    ] {
        let text = fs::read_to_string(fixture_path(relative)).unwrap();
        for token in [
            "PRIVATE KEY",
            "BEGIN ENCRYPTED PRIVATE KEY",
            "secretKey",
            "seed_phrase",
            "mnemonic",
        ] {
            assert!(!text.contains(token), "{relative} must not contain {token}");
        }
    }
    let script: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path("rpc/position-script.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(script["secretMaterial"], false);
    let wire: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path("transactions/position-wire.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(wire["secretMaterial"], false);

    let first = RuntimeKey::generate();
    let second = RuntimeKey::generate();
    assert_ne!(first.public_key_bytes(), second.public_key_bytes());
    assert_eq!(
        first.wallet().bytes(),
        first.public_key_bytes(),
        "wallet is derived from the ephemeral runtime key"
    );

    // Existing offline vectors remain loadable and reusable unchanged.
    let vector_wallet = WalletAddress::parse(VECTOR_WALLET).unwrap();
    assert_eq!(
        derive_vanilla_obligation_pda(&vector_wallet, MARKET_7U3),
        "CTWj6wfgYeqsKCEUMqzK2fu2icoPQ1iTqFTnnFXygkq8"
    );
    assert_eq!(
        derive_user_metadata_pda(&vector_wallet),
        "8by4w1MD8cEp6HsFZbYsdFMv5SRH8QVaUZ95ctBuiAuN"
    );
    assert_eq!(
        derive_ata(&vector_wallet, USDC_MINT),
        "6NLn3a74zyhh9E88PNbMHFrrvU2Xyc5Kw7ban4ytcrx"
    );
    let existing = load_klend_accounts("existing-7u3.json");
    assert_eq!(existing.len(), 5);
    assert_eq!(existing[OBLIGATION_7U3].data.len(), 3344);
    assert_eq!(existing[RESERVE_7U3].data.len(), 8624);
}

#[test]
fn wire_inspector_matches_fixture_vector_and_v0_lookup_expansion() {
    let (vector, message_bytes, signed_bytes, tables) = wire_fixture();
    let inspected = inspect_message(&message_bytes, &tables).unwrap();
    assert_eq!(inspected.message.encode().unwrap(), message_bytes);
    assert_eq!(inspected.message_bytes, message_bytes);
    let tx = inspect_transaction(&signed_bytes, &tables).unwrap();
    assert_eq!(tx.message_bytes, message_bytes);
    tx.assert_instruction_count(3).unwrap();
    fixture_wire_check(&tx, &vector).unwrap();
    assert_eq!(tx.message.version, WireVersion::V0);
    assert_eq!(
        tx.recent_blockhash_base58(),
        vector["recentBlockhash"].as_str().unwrap()
    );
    // Lookup table expansion resolves both dynamic addresses independently.
    let loaded_base58 =
        |keys: &[[u8; 32]]| -> Vec<String> { keys.iter().map(wire::pubkey_base58).collect() };
    assert_eq!(
        loaded_base58(&tx.loaded_writable),
        vec!["8c753xzXzUwgAAb6V26TAiDqF6r6nMWSz1rLt34TSukA".to_string()]
    );
    assert_eq!(
        loaded_base58(&tx.loaded_readonly),
        vec!["8g1UhTictKSPZri4zXMu4dy4W7QsVJcMZtAEPENTAiQW".to_string()]
    );
    assert_eq!(
        tx.account_at(4).map(wire::pubkey_base58).unwrap(),
        "8c753xzXzUwgAAb6V26TAiDqF6r6nMWSz1rLt34TSukA"
    );
    assert_eq!(
        tx.account_at(5).map(wire::pubkey_base58).unwrap(),
        "8g1UhTictKSPZri4zXMu4dy4W7QsVJcMZtAEPENTAiQW"
    );
    assert_eq!(inspected.loaded_writable, tx.loaded_writable);
    assert_eq!(inspected.loaded_readonly, tx.loaded_readonly);
    assert_eq!(inspected.all_accounts, tx.all_accounts);
    assert_eq!(tx.message.instructions[0].data, vec![2, 64, 66, 15, 0]);
    assert_eq!(tx.message.instructions[1].data, vec![9, 8, 7]);
    assert_eq!(tx.message.instructions[2].data, vec![6, 5]);
}

#[test]
fn runtime_signed_v0_transaction_cross_checks_compiler_and_inspector() {
    let runtime = RuntimeKey::generate();
    let wallet_text = runtime.wallet().as_str().to_string();
    let lookup_address_text = "8g1UhTictKSPZri4zXMu4dy4W7QsVJcMZtAEPENTAiQW";
    let table_key_text = "8UJFkyYNCoxFLnM9U1ZZNrjNj5iZNTJdpHEZseSU1JRU";
    let lookup_address = AccountId::new(lookup_address_text);
    let table_key = AccountId::new(table_key_text);
    let payer = AccountId::new(wallet_text.clone());

    let compute = InstructionPlan::new(
        InstructionKind::ComputeBudget,
        AccountId::new("ComputeBudget111111111111111111111111111111"),
        Vec::new(),
        vec![2, 64, 66, 15, 0],
    )
    .unwrap();
    let deposit = InstructionPlan::new(
        InstructionKind::DepositCollateralV2,
        AccountId::new(KLEND_PROGRAM_ID),
        vec![
            AccountMetaPlan::new(payer.clone(), true, true).unwrap(),
            AccountMetaPlan::new(lookup_address.clone(), false, true).unwrap(),
        ],
        vec![1, 2, 3, 4],
    )
    .unwrap();
    let quote = CollateralQuote::deposit(100, 100, 100, 6, 6, 0, u64::MAX).unwrap();
    let plan = TransactionPlan::new(
        vec![compute, deposit],
        1_000_000,
        vec![table_key.clone()],
        quote,
        ObligationResolution::use_existing(payer.clone()).unwrap(),
        FeeBound::new(5_000).unwrap(),
        Vec::new(),
        false,
    )
    .unwrap();
    let compile = TransactionCompiler::new().compile(&CompileRequest {
        plan,
        fee_payer: payer.clone(),
        recent_blockhash: FIXED_BLOCKHASH.to_string(),
        lookup_tables: vec![LookupTable {
            key: table_key,
            addresses: vec![lookup_address.clone()],
        }],
    });
    let message = compile.into_result().expect("compiled v0 message");
    let signature = runtime.sign(message.bytes());
    let assemble = TransactionAssembler::new().assemble(&AssembleRequest {
        unsigned_message: message.clone(),
        signature: SignatureBytes::from_bytes(signature),
        signer_public_key: runtime.signer_public_key(),
        expected_fee_payer: payer,
    });
    let signed = assemble
        .into_result()
        .expect("assembled signed transaction");

    let wire_tables = vec![WireLookupTable {
        key: wire::pubkey_bytes(table_key_text).unwrap(),
        addresses: vec![wire::pubkey_bytes(lookup_address_text).unwrap()],
    }];
    let inspected = inspect_transaction(signed.bytes(), &wire_tables).unwrap();
    assert_eq!(inspected.signatures.len(), 1);
    assert_eq!(inspected.signatures[0], signature);
    assert_eq!(inspected.message_bytes, message.bytes());
    inspected
        .verify_signature(&runtime.public_key_bytes())
        .expect("runtime signature verifies against exact message bytes");
    assert_eq!(inspected.message.version, WireVersion::V0);
    assert_eq!(inspected.message.instructions.len(), 2);
    assert_eq!(inspected.message.instructions[1].data, vec![1, 2, 3, 4]);
    assert_eq!(
        wire::pubkey_base58(
            inspected
                .program_id_at(inspected.message.instructions[1].program_id_index)
                .unwrap()
        ),
        KLEND_PROGRAM_ID
    );
    assert_eq!(
        inspected
            .loaded_writable
            .iter()
            .map(wire::pubkey_base58)
            .collect::<Vec<_>>(),
        vec![lookup_address_text.to_string()]
    );
    assert_eq!(inspected.recent_blockhash_base58(), FIXED_BLOCKHASH);
    assert_eq!(
        inspected.message.account_keys[0],
        runtime.public_key_bytes()
    );
    assert_eq!(
        MessageDigest::parse_hex(&signed.message_digest().to_hex()).unwrap(),
        MessageDigest::from_bytes(signed.message_digest().bytes())
    );

    // Mutating the runtime-signed transaction bytes invalidates verification.
    let mut mutated = signed.bytes().to_vec();
    // Mutate one signature byte; the wire structure stays valid while the
    // Ed25519 verification must fail.
    mutated[1] ^= 0x01;
    let mutated_tx = inspect_transaction(&mutated, &wire_tables).unwrap();
    assert_eq!(
        mutated_tx
            .verify_signature(&runtime.public_key_bytes())
            .unwrap_err(),
        WireError::InvalidSignature
    );
}

#[test]
fn scripted_rpc_fixture_drives_read_and_tx_transports_on_single_endpoint() {
    let rpc = ScriptedRpc::from_fixture();
    let endpoint = rpc.endpoint().to_string();
    let read = rpc.read_transport();

    let read_outcome = RpcTask::new(&read).run(&RpcCallRequest {
        url: endpoint.clone(),
        query: RpcQuery::ProgramAccounts {
            program_id: AccountId::new(KLEND_PROGRAM_ID),
            filters: Vec::new(),
            data_slice: None,
            cursor: None,
        },
    });
    assert_eq!(read_outcome.result_class, RpcResultClass::Complete);
    assert_eq!(read_outcome.outcome.context_slot, Some(Slot(FIXED_SLOT)));
    assert!(read_outcome.outcome.accounts.is_empty());
    let account_info_outcome = RpcTask::new(&read).run(&RpcCallRequest {
        url: endpoint.clone(),
        query: RpcQuery::AccountInfo {
            address: AccountId::new(VECTOR_WALLET),
        },
    });
    assert_eq!(account_info_outcome.result_class, RpcResultClass::Complete);
    assert_eq!(
        account_info_outcome.outcome.context_slot,
        Some(Slot(FIXED_SLOT))
    );

    let config = TxSubmitConfig::new(Network::MainnetBeta, &endpoint, Commitment::Confirmed)
        .expect("tx config");
    let tx = rpc.tx_transport();
    let task = TxSubmitTask::new(&tx, &config);
    let blockhash = task.get_latest_blockhash().into_result().unwrap();
    assert_eq!(blockhash.blockhash, FIXED_BLOCKHASH);
    assert_eq!(
        blockhash.last_valid_block_height,
        FIXED_LAST_VALID_BLOCK_HEIGHT
    );
    assert_eq!(blockhash.context_slot, Slot(FIXED_SLOT));

    let (_, message_bytes, signed_bytes, _) = wire_fixture();
    let message = UnsignedMessage::new(message_bytes).unwrap();
    let simulation = task.simulate_transaction(&message).into_result().unwrap();
    assert_eq!(simulation, SimulationOutcome::passed(Some(12_345)));
    let fee = task.get_fee_for_message(&message).into_result().unwrap();
    assert_eq!(fee.lamports, 5_000);
    assert_eq!(fee.context_slot, Slot(FIXED_SLOT));
    assert_eq!(task.get_block_height().into_result().unwrap(), 900);
    assert_eq!(
        task.get_minimum_balance_for_rent_exemption(1032)
            .into_result()
            .unwrap()
            .lamports,
        1_000_000
    );
    let dummy_signature = SignatureBytes::from_bytes([0x11u8; 64]);
    let statuses = task
        .get_signature_statuses(&[dummy_signature])
        .into_result()
        .unwrap();
    assert_eq!(statuses.context_slot, Slot(FIXED_SLOT));
    assert_eq!(
        statuses.statuses,
        vec![SignatureStatus::Confirmed {
            slot: Slot(483_058_500),
            confirmations: Some(1),
        }]
    );

    let signed = SignedTransaction::new(
        signed_bytes.clone(),
        dummy_signature,
        MessageDigest::from_bytes([0u8; 32]),
    )
    .unwrap();
    let mut send_task = TxSubmitTask::new(&tx, &config);
    let send = send_task.send_transaction(&signed).into_result().unwrap();
    assert_eq!(
        send,
        SendOutcome::Accepted {
            signature: dummy_signature
        }
    );
    assert_eq!(rpc.sent_transaction_bytes(), vec![signed_bytes]);

    // Methods not exposed by TxSubmitTask are still dispatched through the
    // same scripted endpoint and trace.
    let balance_response = tx
        .post(&TxRequest {
            url: endpoint.clone(),
            body: json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getBalance",
                "params": [VECTOR_WALLET, {"commitment": "confirmed"}],
            })
            .to_string(),
        })
        .expect("getBalance response");
    let balance: Value = serde_json::from_str(&balance_response.body).unwrap();
    assert_eq!(balance["result"]["value"], 10_000_000_000u64);
    let genesis_response = tx
        .post(&TxRequest {
            url: endpoint.clone(),
            body: json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "getGenesisHash",
                "params": [],
            })
            .to_string(),
        })
        .expect("getGenesisHash response");
    let genesis: Value = serde_json::from_str(&genesis_response.body).unwrap();
    assert_eq!(genesis["result"], FIXED_GENESIS_HASH);

    assert_eq!(
        rpc.methods(),
        vec![
            "getProgramAccounts",
            "getAccountInfo",
            "getLatestBlockhash",
            "simulateTransaction",
            "getFeeForMessage",
            "getBlockHeight",
            "getMinimumBalanceForRentExemption",
            "getSignatureStatuses",
            "sendTransaction",
            "getBalance",
            "getGenesisHash",
        ]
    );
    assert_eq!(
        rpc.trace()
            .iter()
            .filter(|entry| entry.transport == TransportKind::Read)
            .count(),
        2
    );
    assert_eq!(
        rpc.trace()
            .iter()
            .filter(|entry| entry.transport == TransportKind::Tx)
            .count(),
        9
    );
    rpc.assert_single_endpoint(&endpoint);
    assert!(!rpc.trace().is_empty());
}

#[test]
fn temp_store_binding_round_trip_and_failed_write_preserve_bytes() {
    let root = TempRoot::new("store-pos");
    let scope = test_scope();
    let initial = read_binding(&root, &scope);
    assert_eq!(initial.revision, Revision::INITIAL);
    assert_eq!(initial.wallet(), None);

    let first_key = RuntimeKey::generate();
    let first_wallet = first_key.wallet();
    let second_key = RuntimeKey::generate();
    let second_wallet = second_key.wallet();
    assert_eq!(
        bind_wallet(&root, &scope, Revision::INITIAL, &first_wallet),
        StoreWriteResult::Applied(Revision(1))
    );
    let before = root.snapshot_files();
    assert!(!before.is_empty(), "binding must be a real file on disk");
    assert_eq!(read_binding(&root, &scope).wallet(), Some(&first_wallet));

    // Stale revision is a conflict and leaves the exact bound bytes untouched.
    let conflict = bind_wallet(&root, &scope, Revision::INITIAL, &second_wallet);
    assert!(matches!(conflict, StoreWriteResult::Conflict(_)));
    assert_eq!(root.snapshot_files(), before);
    assert_eq!(read_binding(&root, &scope).wallet(), Some(&first_wallet));

    // An independent LocalStore handle reads the same filesystem root.
    let store_again = LocalStore::new(root.path());
    let read = StoreReadTask::new(&store_again).run(&scope).result;
    match read {
        ProcessResult::Completed(binding) => {
            assert_eq!(binding.revision, Revision(1));
            assert_eq!(binding.wallet(), Some(&first_wallet));
        }
        other => panic!("unexpected store read: {other:?}"),
    }
    let raw = root.snapshot_files();
    let binding_entry = raw
        .iter()
        .find(|entry| entry.relative_path.ends_with("mainnet-beta.json"))
        .expect("binding file snapshot");
    assert!(
        String::from_utf8_lossy(&binding_entry.bytes).contains(first_wallet.as_str()),
        "bound wallet is persisted in filesystem bytes"
    );
    let _ = StoreWriteTask::new(&store_again);
}

#[test]
fn cross_process_shared_temp_root_is_visible_across_processes() {
    let root = TempRoot::new("xproc");
    let scope = test_scope();
    let first_wallet = RuntimeKey::generate().wallet();
    let second_wallet = RuntimeKey::generate().wallet();
    assert_eq!(
        bind_wallet(&root, &scope, Revision::INITIAL, &first_wallet),
        StoreWriteResult::Applied(Revision(1))
    );
    let root_path = root.path().to_path_buf();
    let output = Command::new(std::env::current_exe().expect("current test binary"))
        .args([
            "--ignored",
            "--exact",
            "cross_process_shared_root_child",
            "--nocapture",
        ])
        .env("KAMINO_POSITION_CHILD_ROOT", &root_path)
        .env("KAMINO_POSITION_CHILD_WALLET_A", first_wallet.as_str())
        .env("KAMINO_POSITION_CHILD_WALLET_B", second_wallet.as_str())
        .output()
        .expect("spawn shared-root child test process");
    assert!(
        output.status.success(),
        "child process failed: status={}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("CHILD_SHARED_ROOT_OK"),
        "child must report shared-root success"
    );
    let after = read_binding(&root, &scope);
    assert_eq!(after.revision, Revision(2));
    assert_eq!(after.wallet(), Some(&second_wallet));
    let marker = String::from_utf8(root.read_file("cross-process/marker.txt")).unwrap();
    assert!(marker.contains(&format!("wallet={}", second_wallet.as_str())));
    assert!(root.path().is_dir(), "parent root survives child exit");
    let relative: Vec<String> = root
        .snapshot_files()
        .into_iter()
        .map(|entry| entry.relative_path)
        .collect();
    assert!(relative.iter().any(|path| path.ends_with("marker.txt")));
    assert!(
        relative
            .iter()
            .any(|path| path.ends_with("mainnet-beta.json"))
    );
}

#[test]
#[ignore = "spawned by cross_process_shared_temp_root_is_visible_across_processes"]
fn cross_process_shared_root_child() {
    let root_path = std::env::var("KAMINO_POSITION_CHILD_ROOT").expect("child root env");
    let wallet_a = WalletAddress::parse(
        &std::env::var("KAMINO_POSITION_CHILD_WALLET_A").expect("child wallet A env"),
    )
    .unwrap();
    let wallet_b = WalletAddress::parse(
        &std::env::var("KAMINO_POSITION_CHILD_WALLET_B").expect("child wallet B env"),
    )
    .unwrap();
    let root = TempRoot::open_shared(&root_path);
    let scope = test_scope();
    let current = read_binding(&root, &scope);
    assert_eq!(current.revision, Revision(1));
    assert_eq!(current.wallet(), Some(&wallet_a));
    let result = bind_wallet(&root, &scope, Revision(1), &wallet_b);
    assert_eq!(result, StoreWriteResult::Applied(Revision(2)));
    root.write_file(
        "cross-process/marker.txt",
        format!(
            "child_pid={}\nwallet={}\n",
            std::process::id(),
            wallet_b.as_str()
        )
        .as_bytes(),
    );
    println!("CHILD_SHARED_ROOT_OK pid={}", std::process::id());
}

#[test]
fn legacy_host_refusal_uses_shared_assertions_with_zero_external_calls() {
    let root = TempRoot::new("legacy-host");
    let runtime = RuntimeKey::generate();
    let wallet = runtime.wallet();
    let signer = FakeSignerServer::start(root.path(), runtime.clone(), SignerMode::Normal);
    let rpc = ScriptedRpc::from_fixture();
    let (accounts, obligations) = adapt_klend_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedKlendSource::new(accounts).with_page(page_with(obligations));
    let source_calls = source.calls();
    let portfolio = ForbiddenPortfolioTransport::new();
    let metrics = ForbiddenMetricsSource::new();
    let mut runner = kamino_agent_host::RealTaskRunner::new(
        root.store(),
        Box::new(portfolio.clone()),
        PortfolioConfig::default(),
        Box::new(source),
        Box::new(metrics.clone()),
        Box::new(NullTerminal),
    )
    .with_write_transport(Box::new(rpc.tx_transport()))
    .with_write_rpc_url(rpc.endpoint())
    .with_signer_socket(signer.socket_path());
    let config = HostConfig::standard()
        .with_rpc_url(rpc.endpoint())
        .with_signer_socket(signer.socket_path());
    let clock = TestClock::standard();
    let sleeper = RecordingSleeper::new();
    let mut io = ScriptedHostIo::new().with_confirm_answer(WriteConfirmationAnswer::Confirmed);
    let request = WriteHostRequest {
        request_id: RequestId("req-position-legacy".to_string()),
        scope: test_scope(),
        operation: WriteOperation::DepositCollateral,
        mode: OutputMode::Json,
        wallet: Some(wallet),
        market: AccountId::new(MARKET_7U3),
        obligation: None,
        reserve: AccountId::new(RESERVE_7U3),
        amount: AmountSpec::LiquidityBaseUnits(1_000_001),
        confirm_digest: None,
    };
    let outcome =
        Host::new_with_sleeper(&mut runner, &clock, &mut io, config, &sleeper).run_write(request);
    assert_legacy_write_refused(&outcome);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    assert!(outcome.report.expect("report").signature().is_none());
    rpc.assert_no_calls();
    portfolio.assert_no_calls();
    metrics.assert_no_calls();
    signer.assert_zero_contact();
    assert!(source_calls.borrow().is_empty());
    assert_eq!(sleeper.count(), 0);
    let after = root.snapshot_files();
    assert!(
        after
            .iter()
            .all(|entry| !entry.relative_path.ends_with("mainnet-beta.json")),
        "legacy refusal must not write the binding store"
    );
}

#[test]
fn cli_harness_runs_legacy_refusal_help_and_syntax_errors_offline() {
    let harness = CliHarness::new("cli");
    let run = harness.run(&[
        "deposit-collateral",
        "--market",
        MARKET_7U3,
        "--reserve",
        RESERVE_7U3,
        "--liquidity-base-units",
        "1000000",
        "--wallet",
        VECTOR_WALLET,
        "--json",
    ]);
    run.assert_exit(1);
    run.assert_no_sensitive_output();
    run.assert_no_root_path(harness.root());
    let report = run.json();
    assert_eq!(report["schemaVersion"], "tx-output/v1");
    assert_eq!(report["status"], "refused");
    assert_eq!(report["errorCode"], "UnsupportedOperation");
    assert!(report["signature"].is_null());

    let help = harness.run(&["--help"]);
    help.assert_exit(0);
    assert!(help.stdout.contains("deposit-collateral"));
    assert!(help.stdout.contains("withdraw-collateral"));
    help.assert_no_sensitive_output();
    help.assert_no_root_path(harness.root());

    let syntax = harness.run(&[
        "withdraw-collateral",
        "--market",
        MARKET_7U3,
        "--reserve",
        RESERVE_7U3,
        "--liquidity-base-units",
        "1",
    ]);
    syntax.assert_exit(2);
    syntax.assert_no_sensitive_output();
    syntax.assert_no_root_path(harness.root());
    assert!(syntax.stdout.is_empty());
}

fn _noop_imports(_: BTreeMap<String, ChainAccount>, _: PathBuf) {}
