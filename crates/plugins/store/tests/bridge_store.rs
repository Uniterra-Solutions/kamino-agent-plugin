//! I08 bridge store acceptance tests: two independent task/namespace pairs,
//! durable transfer record CAS and last-known facts, one-step 300s preview
//! claim/signature/outcome CAS, cross-step reuse and expiry rejection, restart
//! durability, integrity/security rejection and single-winner cross-process
//! claim.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::{
    BindingChange, ConditionalWriteProposal, ProcessResult, StoreWriteResult,
};
use uniclaviger_data::shapes::{
    MintId, Network, RequestId, Revision, SafeErrorCode, Scope, Timestamp, WalletAddress,
};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_store::{
    BridgePreviewOutcome, BridgePreviewSignatureStage, BridgePreviewTask, BridgeRecordTask,
    LocalStore, StoreWriteTask,
};

const ISSUED: i64 = 1_000_000;
const EXPIRES: i64 = ISSUED + BRIDGE_PREVIEW_TTL_MILLIS;
const NOW: i64 = ISSUED + 1_000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-bridge-store-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn store(&self) -> LocalStore {
        LocalStore::new(&self.path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sol(byte: u8) -> WalletAddress {
    WalletAddress::from_bytes([byte; 32])
}

fn evm(byte: u8) -> EvmAddress {
    EvmAddress::from_bytes([byte; 20]).unwrap()
}

fn mint() -> MintId {
    MintId(sol(9).to_string())
}

fn eth_to_sol() -> BridgeRoute {
    BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta).unwrap()
}

fn solana_recipient(owner: u8, ata: u8) -> BridgeRecipient {
    let recipient =
        SolanaUsdcRecipient::new(sol(owner), mint(), sol(ata), mint(), sol(owner)).unwrap();
    BridgeRecipient::solana(recipient).unwrap()
}

fn recipient_for(route: BridgeRoute) -> BridgeRecipient {
    if route.destination() == BridgeChain::SolanaMainnetBeta {
        solana_recipient(0x55, 0x66)
    } else {
        BridgeRecipient::evm(route.destination(), evm(0x77)).unwrap()
    }
}

fn payer_for(route: BridgeRoute) -> ChainAccountAddress {
    if route.source() == BridgeChain::SolanaMainnetBeta {
        ChainAccountAddress::solana(sol(0x12))
    } else {
        ChainAccountAddress::evm(route.source(), evm(0x11)).unwrap()
    }
}

fn asset_for(route: BridgeRoute) -> NativeUsdcAsset {
    match route.source() {
        BridgeChain::EthereumMainnet => NativeUsdcAsset::evm(route.source(), evm(0x22)).unwrap(),
        BridgeChain::ArbitrumOne => NativeUsdcAsset::evm(route.source(), evm(0x33)).unwrap(),
        BridgeChain::SolanaMainnetBeta => NativeUsdcAsset::solana(mint()).unwrap(),
    }
}

fn verified_for(route: BridgeRoute, amount: UsdcAmount) -> VerifiedTransferFacts {
    VerifiedTransferFacts::new(
        route.source_domain(),
        route.destination_domain(),
        asset_for(route),
        amount,
        recipient_for(route),
    )
    .unwrap()
}

fn message_id(byte: u8) -> MessageId {
    MessageId::from_bytes([byte; 32]).unwrap()
}

fn digest(byte: u8) -> BridgeDigest {
    BridgeDigest::from_bytes([byte; 32])
}

fn evm_tx(chain: BridgeChain, byte: u8) -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::evm(chain, EvmTransactionHash::from_bytes([byte; 32]).unwrap())
        .unwrap()
}

fn sol_tx(byte: u8) -> BridgeTransactionIdentity {
    BridgeTransactionIdentity::solana(SignatureBytes::from_bytes([byte; 64]))
}

fn step_record(
    step: BridgeWriteStep,
    state: BridgeStepState,
    tx: Option<BridgeTransactionIdentity>,
    digest: Option<BridgeDigest>,
) -> BridgeStepRecord {
    BridgeStepRecord::new(step, state, tx, digest).unwrap()
}

fn now(millis: i64) -> Timestamp {
    Timestamp::from_millis(millis)
}

fn timestamp(millis: i64) -> Timestamp {
    Timestamp::from_millis(millis)
}

fn transfer_id(text: &str) -> BridgeTransferId {
    BridgeTransferId::parse(text).unwrap()
}

fn initial_record(id: &str, updated_at: i64) -> BridgeTransferRecord {
    let route = eth_to_sol();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    BridgeTransferRecord::new(
        transfer_id(id),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Precheck,
        BridgeNextStep::Precheck,
        None,
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        vec![LastKnownFact::new("sourceRequest", "request-0001", timestamp(1_000)).unwrap()],
        timestamp(updated_at),
    )
    .unwrap()
}

fn burn_unknown_record(id: &str, updated_at: i64) -> BridgeTransferRecord {
    let route = eth_to_sol();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let tx = evm_tx(route.source(), 6);
    BridgeTransferRecord::new(
        transfer_id(id),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnUnknown,
        BridgeNextStep::CheckStatus,
        Some(tx.clone()),
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::SubmitUnknown,
            Some(tx),
            Some(digest(0xa1)),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        vec![
            LastKnownFact::new("sourceRequest", "request-0001", timestamp(1_000)).unwrap(),
            LastKnownFact::new("burnSubmission", "unknown", timestamp(2_000)).unwrap(),
        ],
        timestamp(updated_at),
    )
    .unwrap()
}

fn completed_record(id: &str, updated_at: i64) -> BridgeTransferRecord {
    let route = eth_to_sol();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let burn_tx = evm_tx(route.source(), 6);
    let receive_tx = sol_tx(7);
    let approve_tx = evm_tx(route.source(), 8);
    BridgeTransferRecord::new(
        transfer_id(id),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Completed,
        BridgeNextStep::Complete,
        Some(burn_tx.clone()),
        Some(message_id(3)),
        Some(verified_for(route, amount)),
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::Confirmed,
            Some(approve_tx),
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Confirmed,
            Some(burn_tx),
            Some(digest(0xa1)),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Confirmed,
            Some(receive_tx),
            Some(digest(0xb2)),
        ),
        vec![
            LastKnownFact::new("sourceRequest", "request-0001", timestamp(1_000)).unwrap(),
            LastKnownFact::new("lastStatus", "completed", timestamp(3_000)).unwrap(),
        ],
        timestamp(updated_at),
    )
    .unwrap()
}

fn preview_record(
    digest_value: BridgeDigest,
    id: &str,
    step: BridgeWriteStep,
    revision: Revision,
    state: BridgePreviewState,
) -> BridgePreviewRecord {
    let route = eth_to_sol();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let message = if step == BridgeWriteStep::Approve {
        None
    } else {
        Some(message_id(3))
    };
    BridgePreviewRecord::new(
        digest_value,
        transfer_id(id),
        RequestId("request-0001".to_string()),
        step,
        route,
        amount,
        BridgeMode::Standard,
        UsdcFee::ZERO,
        recipient_for(route),
        message,
        b"canonical-bridge-payload".to_vec(),
        "nonce-1",
        now(ISSUED),
        now(EXPIRES),
        revision,
        state,
    )
    .unwrap()
}

fn signature_for(route: BridgeRoute, step: BridgeWriteStep, byte: u8) -> BridgeSignature {
    let chain = match step {
        BridgeWriteStep::Approve | BridgeWriteStep::Burn => route.source(),
        BridgeWriteStep::Receive => route.destination(),
    };
    let len = if chain == BridgeChain::SolanaMainnetBeta {
        64
    } else {
        65
    };
    BridgeSignature::new(chain, vec![byte; len]).unwrap()
}

fn records_root(root: &Path) -> PathBuf {
    root.join("bridge-transfers")
}

fn records_dir(root: &Path) -> PathBuf {
    records_root(root).join("v1")
}

fn record_path(root: &Path, id: &str) -> PathBuf {
    records_dir(root).join(format!("{id}.json"))
}

fn record_lock(root: &Path) -> PathBuf {
    records_dir(root).join(".lock")
}

fn previews_root(root: &Path) -> PathBuf {
    root.join("bridge-previews")
}

fn previews_dir(root: &Path) -> PathBuf {
    previews_root(root).join("v1")
}

fn preview_path(root: &Path, digest_value: BridgeDigest) -> PathBuf {
    previews_dir(root).join(format!("{}.json", digest_value.to_hex()))
}

fn preview_lock(root: &Path) -> PathBuf {
    previews_dir(root).join(".lock")
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o777
}

fn assert_refused_record(result: ProcessResult<BridgeTransferRecord>, code: SafeErrorCode) {
    match result {
        ProcessResult::Refused(error) => assert_eq!(error.code, code),
        other => panic!("expected refusal with {code:?}, got {other:?}"),
    }
}

fn assert_refused_record_load(
    result: ProcessResult<(Revision, BridgeTransferRecord)>,
    code: SafeErrorCode,
) {
    match result {
        ProcessResult::Refused(error) => assert_eq!(error.code, code),
        other => panic!("expected record load refusal with {code:?}, got {other:?}"),
    }
}

fn assert_not_completed_record(result: ProcessResult<BridgeTransferRecord>) {
    assert!(
        !matches!(result, ProcessResult::Completed(_)),
        "record operation must not be accepted: {result:?}"
    );
}

fn assert_refused_preview(result: ProcessResult<BridgePreviewRecord>, code: SafeErrorCode) {
    match result {
        ProcessResult::Refused(error) => assert_eq!(error.code, code),
        other => panic!("expected refusal with {code:?}, got {other:?}"),
    }
}

fn assert_not_completed_preview(result: ProcessResult<BridgePreviewRecord>) {
    assert!(
        !matches!(result, ProcessResult::Completed(_)),
        "preview operation must not be accepted: {result:?}"
    );
}

#[test]
fn bridge_namespaces_are_separate_and_existing_binding_is_untouched() {
    let temp = TempDir::new("layout");
    let store = temp.store();

    // Existing binding bytes remain unchanged across all bridge store work.
    let scope = Scope::new("config-bridge", Network::MainnetBeta);
    let wallet = WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let write = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision: Revision::INITIAL,
        change: BindingChange::Set(wallet),
    });
    assert_eq!(write.result, StoreWriteResult::Applied(Revision(1)));
    let binding_path = temp
        .path
        .join(scope.config_id.0.as_str())
        .join(format!("{}.json", scope.network.as_str()));
    let binding_before = fs::read(&binding_path).unwrap();

    let record_task = BridgeRecordTask::new(&store);
    let preview_task = BridgePreviewTask::new(&store);
    let id = "transfer-layout";

    // Missing record and missing preview report explicit unavailable answers.
    assert!(matches!(
        record_task.load(&transfer_id(id), now(NOW)),
        ProcessResult::Unavailable(_)
    ));
    assert!(matches!(
        preview_task.load(digest(0x11), now(NOW)),
        ProcessResult::Unavailable(_)
    ));
    assert!(!records_root(&temp.path).exists());
    assert!(!previews_root(&temp.path).exists());

    let record = initial_record(id, NOW);
    assert_eq!(
        record_task.run(record.clone(), Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(record.clone())
    );
    let available = preview_record(
        digest(0x11),
        id,
        BridgeWriteStep::Approve,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        preview_task.create(&available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available.clone())
    );

    // Separate namespaces, private directories and owner-only files.
    assert_eq!(mode(&records_root(&temp.path)), 0o700);
    assert_eq!(mode(&records_dir(&temp.path)), 0o700);
    assert_eq!(mode(&record_path(&temp.path, id)), 0o600);
    assert_eq!(mode(&record_lock(&temp.path)), 0o600);
    assert_eq!(mode(&previews_root(&temp.path)), 0o700);
    assert_eq!(mode(&previews_dir(&temp.path)), 0o700);
    assert_eq!(mode(&preview_path(&temp.path, digest(0x11))), 0o600);
    assert_eq!(mode(&preview_lock(&temp.path)), 0o600);
    assert!(!record_path(&temp.path, id).starts_with(previews_dir(&temp.path)));
    assert!(!preview_path(&temp.path, digest(0x11)).starts_with(records_dir(&temp.path)));

    // Neither task creates the other namespace's content, and stored JSON
    // contains no secret fields.
    let record_json = fs::read_to_string(record_path(&temp.path, id)).unwrap();
    let preview_json = fs::read_to_string(preview_path(&temp.path, digest(0x11))).unwrap();
    for text in [&record_json, &preview_json] {
        let lower = text.to_ascii_lowercase();
        for forbidden in [
            "private_key",
            "privatekey",
            "passphrase",
            "seed_phrase",
            "mnemonic",
            "secret",
        ] {
            assert!(
                !lower.contains(forbidden),
                "stored bytes must not contain {forbidden}"
            );
        }
    }
    let record_value: serde_json::Value = serde_json::from_str(&record_json).unwrap();
    assert_eq!(
        record_value["storageVersion"],
        "bridge-transfer-record-store/v1"
    );
    assert_eq!(
        record_value["record"]["schemaVersion"],
        "bridge-transfer/v1"
    );
    assert_eq!(record_value["record"]["transferId"], id);
    let preview_value: serde_json::Value = serde_json::from_str(&preview_json).unwrap();
    assert_eq!(preview_value["schemaVersion"], "bridge-preview/v1");
    assert_eq!(preview_value["digest"], digest(0x11).to_hex());
    assert_eq!(fs::read(&binding_path).unwrap(), binding_before);

    // Position preview namespace is not created or touched by bridge tasks.
    assert!(!temp.path.join("position-previews").exists());
}

#[test]
fn record_create_cas_reopen_last_known_facts_and_completed_steps() {
    let temp = TempDir::new("record");
    let store = temp.store();
    let task = BridgeRecordTask::new(&store);
    let id = transfer_id("transfer-cas");

    let initial = initial_record(id.as_str(), NOW);
    // Counterexamples: wrong initial revision, timestamp mismatch, backwards
    // clock and stale revision never create or overwrite a record.
    assert_refused_record(
        task.run(initial.clone(), Revision(1), now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert_refused_record(
        task.run(initial.clone(), Revision::INITIAL, now(NOW + 1)),
        SafeErrorCode::ContractViolation,
    );
    assert!(!record_path(&temp.path, id.as_str()).exists());

    assert_eq!(
        task.run(initial.clone(), Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(initial.clone())
    );
    let file = record_path(&temp.path, id.as_str());
    let original = fs::read(&file).unwrap();

    // A concurrent duplicate create still expecting revision zero conflicts and
    // leaves the original bytes identical.
    assert_refused_record(
        task.run(
            initial_record(id.as_str(), NOW + 10),
            Revision::INITIAL,
            now(NOW + 10),
        ),
        SafeErrorCode::WriteConflict,
    );
    assert_eq!(fs::read(&file).unwrap(), original);

    // Valid CAS update advances the revision; stale expected revision conflicts.
    let updated = initial_record(id.as_str(), NOW + 100);
    assert_eq!(
        task.run(updated.clone(), Revision(1), now(NOW + 100)),
        ProcessResult::Completed(updated.clone())
    );
    assert_refused_record(
        task.run(
            initial_record(id.as_str(), NOW + 200),
            Revision(1),
            now(NOW + 200),
        ),
        SafeErrorCode::WriteConflict,
    );
    let reopened = LocalStore::new(&temp.path);
    let reopened_task = BridgeRecordTask::new(&reopened);
    let (revision, loaded) = match reopened_task.load(&id, now(NOW + 100)) {
        ProcessResult::Completed((revision, record)) => (revision, record),
        other => panic!("record must reload after reopen: {other:?}"),
    };
    assert_eq!(revision, Revision(2));
    assert_eq!(loaded, updated);
    assert_eq!(loaded.last_known().len(), 1);
    assert_eq!(loaded.last_known()[0].key(), "sourceRequest");

    // Clock regression on load and backwards update timestamps are refused.
    assert_refused_record_load(
        reopened_task.load(&id, now(NOW - 1)),
        SafeErrorCode::ContractViolation,
    );

    // Immutable identity fields cannot change under the same transfer id.
    let route = eth_to_sol();
    let tampered = BridgeTransferRecord::new(
        id.clone(),
        route,
        RequestId("request-other".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Precheck,
        BridgeNextStep::Precheck,
        None,
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        vec![LastKnownFact::new("sourceRequest", "changed", timestamp(1_000)).unwrap()],
        timestamp(NOW + 300),
    )
    .unwrap();
    let before_tampered = fs::read(&file).unwrap();
    assert_refused_record(
        reopened_task.run(tampered, Revision(2), now(NOW + 300)),
        SafeErrorCode::ContractViolation,
    );
    assert_eq!(fs::read(&file).unwrap(), before_tampered);

    // Last-known facts cannot be dropped and observed times cannot go back.
    let dropped_facts = BridgeTransferRecord::new(
        id.clone(),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::Precheck,
        BridgeNextStep::Precheck,
        None,
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        Vec::new(),
        timestamp(NOW + 400),
    )
    .unwrap();
    assert_refused_record(
        reopened_task.run(dropped_facts, Revision(2), now(NOW + 400)),
        SafeErrorCode::ContractViolation,
    );

    // Complete through a confirmed burn, verified facts and confirmed receive.
    let completed = completed_record(id.as_str(), NOW + 500);
    assert_eq!(
        reopened_task.run(completed.clone(), Revision(2), now(NOW + 500)),
        ProcessResult::Completed(completed.clone())
    );
    let (revision, loaded) = match reopened_task.load(&id, now(NOW + 500)) {
        ProcessResult::Completed(value) => value,
        other => panic!("completed record load failed: {other:?}"),
    };
    assert_eq!(revision, Revision(3));
    assert_eq!(loaded.status(), BridgeTransferStatus::Completed);
    assert_eq!(loaded.next_step(), BridgeNextStep::Complete);
    assert!(loaded.burn_tx().is_some());
    assert!(loaded.message_id().is_some());
    assert!(loaded.verified().is_some());
    assert_eq!(loaded.burn().state(), BridgeStepState::Confirmed);
    assert_eq!(loaded.receive().state(), BridgeStepState::Confirmed);

    // Completed step identities are immutable: changing a confirmed tx or
    // reverting completion is refused and old bytes stay.
    let before_regression = fs::read(&file).unwrap();
    let regressed = initial_record(id.as_str(), NOW + 600);
    assert_not_completed_record(reopened_task.run(regressed, Revision(3), now(NOW + 600)));
    assert_eq!(fs::read(&file).unwrap(), before_regression);

    let changed_receive_tx = completed_record(id.as_str(), NOW + 700);
    let route = eth_to_sol();
    let changed_receive_tx = BridgeTransferRecord::new(
        changed_receive_tx.transfer_id().clone(),
        route,
        changed_receive_tx.source_request_id().clone(),
        changed_receive_tx.payer().clone(),
        changed_receive_tx.recipient().clone(),
        changed_receive_tx.amount(),
        changed_receive_tx.mode(),
        changed_receive_tx.fee_bound(),
        BridgeTransferStatus::Completed,
        BridgeNextStep::Complete,
        changed_receive_tx.burn_tx().cloned(),
        changed_receive_tx.message_id(),
        changed_receive_tx.verified().cloned(),
        changed_receive_tx.approve().clone(),
        changed_receive_tx.burn().clone(),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::Confirmed,
            Some(sol_tx(9)),
            Some(digest(0xb2)),
        ),
        changed_receive_tx.last_known().to_vec(),
        timestamp(NOW + 700),
    )
    .unwrap();
    assert_not_completed_record(reopened_task.run(changed_receive_tx, Revision(3), now(NOW + 700)));
    assert_eq!(fs::read(&file).unwrap(), before_regression);
}

#[test]
fn record_unknown_keeps_lookup_clues_and_never_rewrites_failed_or_completed() {
    let temp = TempDir::new("unknown-record");
    let store = temp.store();
    let task = BridgeRecordTask::new(&store);
    let id = transfer_id("transfer-unknown");

    let unknown = burn_unknown_record(id.as_str(), NOW);
    assert_eq!(
        task.run(unknown.clone(), Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(unknown.clone())
    );

    // A fresh session without any local preview reads the unknown record and
    // its last-known lookup clues.
    let reopened = LocalStore::new(&temp.path);
    let reopened_task = BridgeRecordTask::new(&reopened);
    let (revision, loaded) = match reopened_task.load(&id, now(NOW + 50)) {
        ProcessResult::Completed(value) => value,
        other => panic!("unknown record must reload: {other:?}"),
    };
    assert_eq!(revision, Revision(1));
    assert_eq!(loaded.status(), BridgeTransferStatus::BurnUnknown);
    assert_eq!(loaded.burn().state(), BridgeStepState::SubmitUnknown);
    assert_eq!(loaded.last_known().len(), 2);
    assert_eq!(loaded.last_known()[1].key(), "burnSubmission");
    assert_eq!(loaded.last_known()[1].value(), "unknown");
    assert!(loaded.burn_tx().is_some());
    assert!(!previews_root(&temp.path).exists());

    // Unknown step/status cannot be rewritten as failed or completed.
    let route = eth_to_sol();
    let burn_tx = evm_tx(route.source(), 6);
    let failed = BridgeTransferRecord::new(
        id.clone(),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnFailed,
        BridgeNextStep::Resume,
        Some(burn_tx.clone()),
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Failed,
            Some(burn_tx.clone()),
            Some(digest(0xa1)),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        burn_unknown_record(id.as_str(), NOW + 100)
            .last_known()
            .to_vec(),
        timestamp(NOW + 100),
    )
    .unwrap();
    let before = fs::read(record_path(&temp.path, id.as_str())).unwrap();
    assert_refused_record(
        reopened_task.run(failed, Revision(1), now(NOW + 100)),
        SafeErrorCode::ContractViolation,
    );
    assert_eq!(
        fs::read(record_path(&temp.path, id.as_str())).unwrap(),
        before
    );

    // Keeping the unknown step while appending a fresh lookup fact is allowed.
    let mut facts = unknown.last_known().to_vec();
    facts.push(
        LastKnownFact::new("sourceRpcLookup", "pending_receipt", timestamp(NOW + 150)).unwrap(),
    );
    let observed = BridgeTransferRecord::new(
        id.clone(),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnUnknown,
        BridgeNextStep::CheckStatus,
        Some(burn_tx.clone()),
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::SubmitUnknown,
            Some(burn_tx),
            Some(digest(0xa1)),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        facts,
        timestamp(NOW + 200),
    )
    .unwrap();
    assert_eq!(
        reopened_task.run(observed.clone(), Revision(1), now(NOW + 200)),
        ProcessResult::Completed(observed.clone())
    );
    let (revision, loaded) = match reopened_task.load(&id, now(NOW + 300)) {
        ProcessResult::Completed(value) => value,
        other => panic!("observed unknown must reload: {other:?}"),
    };
    assert_eq!(revision, Revision(2));
    assert_eq!(loaded.status(), BridgeTransferStatus::BurnUnknown);
    assert_eq!(loaded.last_known().len(), 3);
    assert_eq!(loaded.last_known()[2].key(), "sourceRpcLookup");

    // The preview task cannot read or advance the record namespace.
    assert!(
        !preview_path(&temp.path, digest(0xa1)).exists(),
        "record step digest is not a preview file"
    );
    let preview_task = BridgePreviewTask::new(&reopened);
    assert!(matches!(
        preview_task.load(digest(0xa1), now(NOW + 300)),
        ProcessResult::Unavailable(_)
    ));
}

#[test]
fn record_corruption_version_symlink_and_half_write_reject_without_overwrite() {
    let temp = TempDir::new("record-integrity");
    let store = temp.store();
    let task = BridgeRecordTask::new(&store);
    let id = transfer_id("transfer-integrity");
    let initial = initial_record(id.as_str(), NOW);
    assert_eq!(
        task.run(initial.clone(), Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(initial.clone())
    );
    let file = record_path(&temp.path, id.as_str());
    let original = fs::read(&file).unwrap();

    // Symbolic link at the record path is rejected and target stays untouched.
    let backup = temp.path.join("record-backup.json");
    fs::rename(&file, &backup).unwrap();
    symlink(&backup, &file).unwrap();
    assert_refused_record_load(task.load(&id, now(NOW)), SafeErrorCode::SettingCorrupt);
    assert_refused_record(
        task.run(
            initial_record(id.as_str(), NOW + 100),
            Revision::INITIAL,
            now(NOW + 100),
        ),
        SafeErrorCode::SettingCorrupt,
    );
    assert_eq!(fs::read(&backup).unwrap(), original);
    fs::remove_file(&file).unwrap();
    fs::rename(&backup, &file).unwrap();

    // Symbolic link at the namespace directory is rejected.
    let dir_backup = temp.path.join("records-backup");
    fs::rename(records_root(&temp.path), &dir_backup).unwrap();
    symlink(&dir_backup, records_root(&temp.path)).unwrap();
    assert_refused_record_load(task.load(&id, now(NOW)), SafeErrorCode::SettingCorrupt);
    assert_refused_record(
        task.run(
            initial_record(id.as_str(), NOW + 100),
            Revision::INITIAL,
            now(NOW + 100),
        ),
        SafeErrorCode::SettingCorrupt,
    );
    fs::remove_file(records_root(&temp.path)).unwrap();
    fs::rename(&dir_backup, records_root(&temp.path)).unwrap();

    // Wrong file mode and lock symlink are rejected.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert_refused_record_load(task.load(&id, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let lock_backup = temp.path.join("record-lock-backup");
    fs::rename(record_lock(&temp.path), &lock_backup).unwrap();
    symlink(&lock_backup, record_lock(&temp.path)).unwrap();
    assert_refused_record_load(task.load(&id, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::remove_file(record_lock(&temp.path)).unwrap();
    fs::rename(&lock_backup, record_lock(&temp.path)).unwrap();

    // Corrupt half-write bytes and unknown version are refused explicitly.
    let half = &original[..original.len() / 2];
    fs::write(&file, half).unwrap();
    assert_refused_record_load(task.load(&id, now(NOW)), SafeErrorCode::SettingCorrupt);
    let half_before = fs::read(&file).unwrap();
    assert_refused_record(
        task.run(
            initial_record(id.as_str(), NOW + 200),
            Revision::INITIAL,
            now(NOW + 200),
        ),
        SafeErrorCode::SettingCorrupt,
    );
    assert_eq!(fs::read(&file).unwrap(), half_before);

    let wrong_storage_version = String::from_utf8(original.clone()).unwrap().replace(
        "bridge-transfer-record-store/v1",
        "bridge-transfer-record-store/v2",
    );
    fs::write(&file, wrong_storage_version.as_bytes()).unwrap();
    assert_refused_record_load(
        task.load(&id, now(NOW)),
        SafeErrorCode::SettingInvalidVersion,
    );

    let wrong_schema_version = String::from_utf8(original.clone())
        .unwrap()
        .replace("bridge-transfer/v1", "bridge-transfer/v2");
    fs::write(&file, wrong_schema_version.as_bytes()).unwrap();
    assert_refused_record_load(
        task.load(&id, now(NOW)),
        SafeErrorCode::SettingInvalidVersion,
    );

    // A record stored under another transfer id path is corrupt.
    fs::write(&file, &original).unwrap();
    let other_id = transfer_id("transfer-other");
    let other = initial_record(other_id.as_str(), NOW);
    assert_eq!(
        task.run(other, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(initial_record(other_id.as_str(), NOW))
    );
    fs::write(record_path(&temp.path, other_id.as_str()), &original).unwrap();
    assert_refused_record_load(
        task.load(&other_id, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
}

#[test]
fn preview_create_claim_signature_outcome_and_reopen() {
    let temp = TempDir::new("preview");
    let store = temp.store();
    let task = BridgePreviewTask::new(&store);
    let route = eth_to_sol();
    let d = digest(0x31);

    // Counterexamples before any file exists.
    assert!(matches!(
        task.load(d, now(NOW)),
        ProcessResult::Unavailable(_)
    ));
    let available = preview_record(
        d,
        "transfer-preview",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_refused_preview(
        task.create(&available, Revision::INITIAL, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert_refused_preview(
        task.create(&available, Revision::INITIAL, now(ISSUED - 1)),
        SafeErrorCode::ContractViolation,
    );
    assert_refused_preview(
        task.create(&available, Revision(1), now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert!(!preview_path(&temp.path, d).exists());

    assert_eq!(
        task.create(&available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available.clone())
    );
    let file = preview_path(&temp.path, d);
    // Duplicate create conflicts and keeps the original bytes.
    let before = fs::read(&file).unwrap();
    assert_refused_preview(
        task.create(&available, Revision::INITIAL, now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert_eq!(fs::read(&file).unwrap(), before);

    // Reopen reads the available record in a new store instance.
    let reopened = LocalStore::new(&temp.path);
    let reopened_task = BridgePreviewTask::new(&reopened);
    assert_eq!(
        reopened_task.load(d, now(NOW + 100)),
        ProcessResult::Completed(available)
    );

    // Claim is CAS guarded and only succeeds once.
    assert_refused_preview(
        reopened_task.claim(d, Revision(1), now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert_refused_preview(
        reopened_task.claim(d, Revision::INITIAL, now(ISSUED - 1)),
        SafeErrorCode::ContractViolation,
    );
    assert_refused_preview(
        reopened_task.claim(d, Revision::INITIAL, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    let claimed = match reopened_task.claim(d, Revision::INITIAL, now(NOW)) {
        ProcessResult::Completed(record) => record,
        other => panic!("claim failed: {other:?}"),
    };
    assert_eq!(claimed.revision(), Revision(1));
    assert!(matches!(
        claimed.state(),
        BridgePreviewState::Claimed { claimed_at } if *claimed_at == now(NOW)
    ));

    let sig = signature_for(route, BridgeWriteStep::Burn, 0x5a);
    let other_sig = signature_for(route, BridgeWriteStep::Burn, 0x5b);

    // Wrong order, revision, signature and backwards clock fail while claimed.
    assert_not_completed_preview(reopened_task.record_signature(
        d,
        Revision(1),
        sig.clone(),
        BridgePreviewSignatureStage::Frozen,
        now(NOW + 100),
    ));
    assert_not_completed_preview(reopened_task.outcome(
        d,
        Revision(1),
        BridgePreviewOutcome::Confirmed {
            tx: evm_tx(route.source(), 6),
        },
        now(NOW + 100),
    ));
    assert_refused_preview(
        reopened_task.record_signature(
            d,
            Revision(1),
            sig.clone(),
            BridgePreviewSignatureStage::SignedVerified,
            now(NOW - 1),
        ),
        SafeErrorCode::ContractViolation,
    );
    assert_refused_preview(
        reopened_task.record_signature(
            d,
            Revision::INITIAL,
            sig.clone(),
            BridgePreviewSignatureStage::SignedVerified,
            now(NOW + 100),
        ),
        SafeErrorCode::WriteConflict,
    );

    let signed = match reopened_task.record_signature(
        d,
        Revision(1),
        sig.clone(),
        BridgePreviewSignatureStage::SignedVerified,
        now(NOW + 100),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("signed stage failed: {other:?}"),
    };
    assert_eq!(signed.revision(), Revision(2));
    assert_not_completed_preview(reopened_task.record_signature(
        d,
        Revision(2),
        sig.clone(),
        BridgePreviewSignatureStage::SignedVerified,
        now(NOW + 150),
    ));
    assert_not_completed_preview(reopened_task.record_signature(
        d,
        Revision(2),
        other_sig.clone(),
        BridgePreviewSignatureStage::Frozen,
        now(NOW + 150),
    ));
    let frozen = match reopened_task.record_signature(
        d,
        Revision(2),
        sig.clone(),
        BridgePreviewSignatureStage::Frozen,
        now(NOW + 200),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("frozen stage failed: {other:?}"),
    };
    assert_eq!(frozen.revision(), Revision(3));
    let submitted = match reopened_task.record_signature(
        d,
        Revision(3),
        sig.clone(),
        BridgePreviewSignatureStage::Submitted,
        now(NOW + 300),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("submitted stage failed: {other:?}"),
    };
    assert_eq!(submitted.revision(), Revision(4));
    let confirmed = match reopened_task.outcome(
        d,
        Revision(4),
        BridgePreviewOutcome::Confirmed {
            tx: evm_tx(route.source(), 6),
        },
        now(NOW + 400),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("confirmed outcome failed: {other:?}"),
    };
    assert_eq!(confirmed.revision(), Revision(5));
    assert!(matches!(
        confirmed.state(),
        BridgePreviewState::Confirmed { signature, tx, confirmed_at }
            if *signature == sig
                && tx.chain() == route.source()
                && *confirmed_at == now(NOW + 400)
    ));

    // Terminal states reject every further mutation.
    let terminal = fs::read(&file).unwrap();
    assert_not_completed_preview(reopened_task.outcome(
        d,
        Revision(5),
        BridgePreviewOutcome::Unknown,
        now(NOW + 500),
    ));
    assert_not_completed_preview(reopened_task.record_signature(
        d,
        Revision(5),
        sig.clone(),
        BridgePreviewSignatureStage::Submitted,
        now(NOW + 500),
    ));
    assert_eq!(fs::read(&file).unwrap(), terminal);
}

#[test]
fn preview_cross_step_reuse_expiry_and_unknown_retention() {
    let temp = TempDir::new("preview-cross-step");
    let store = temp.store();
    let task = BridgePreviewTask::new(&store);
    let route = eth_to_sol();

    // A burn preview digest cannot be reused for a receive or approve step.
    let d = digest(0x41);
    let burn = preview_record(
        d,
        "transfer-cross",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&burn, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(burn.clone())
    );
    let before = fs::read(preview_path(&temp.path, d)).unwrap();
    let receive_same_digest = preview_record(
        d,
        "transfer-cross",
        BridgeWriteStep::Receive,
        Revision(1),
        BridgePreviewState::Claimed {
            claimed_at: now(NOW),
        },
    );
    assert_not_completed_preview(task.run(receive_same_digest, Revision::INITIAL, now(NOW)));
    let other_transfer = preview_record(
        d,
        "transfer-other",
        BridgeWriteStep::Burn,
        Revision(1),
        BridgePreviewState::Claimed {
            claimed_at: now(NOW),
        },
    );
    assert_not_completed_preview(task.run(other_transfer, Revision::INITIAL, now(NOW)));
    let duplicate_receive = preview_record(
        d,
        "transfer-cross",
        BridgeWriteStep::Receive,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_refused_preview(
        task.create(&duplicate_receive, Revision::INITIAL, now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert_eq!(fs::read(preview_path(&temp.path, d)).unwrap(), before);

    // Expired available preview is refused at exactly 300s and reclaimed.
    let expired = digest(0x42);
    let expired_record = preview_record(
        expired,
        "transfer-expired",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&expired_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(expired_record)
    );
    assert!(matches!(
        task.load(expired, now(EXPIRES - 1)),
        ProcessResult::Completed(_)
    ));
    assert_refused_preview(
        task.load(expired, now(ISSUED - 1)),
        SafeErrorCode::ContractViolation,
    );
    assert!(preview_path(&temp.path, expired).exists());
    assert_refused_preview(
        task.load(expired, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert!(!preview_path(&temp.path, expired).exists());

    // Expired claim is refused and reclaimed by load.
    let claimed_digest = digest(0x43);
    let claimed_record = preview_record(
        claimed_digest,
        "transfer-claimed",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&claimed_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(claimed_record)
    );
    assert!(matches!(
        task.claim(claimed_digest, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    assert_refused_preview(
        task.load(claimed_digest, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert!(!preview_path(&temp.path, claimed_digest).exists());

    // Unknown outcome after Frozen retains its local signature and stays
    // readable beyond the original 300s lifetime; it never becomes failed or
    // completed afterwards.
    let unknown_digest = digest(0x44);
    let unknown_record = preview_record(
        unknown_digest,
        "transfer-preview-unknown",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&unknown_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(unknown_record)
    );
    let sig = signature_for(route, BridgeWriteStep::Burn, 0x77);
    assert!(matches!(
        task.claim(unknown_digest, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        task.record_signature(
            unknown_digest,
            Revision(1),
            sig.clone(),
            BridgePreviewSignatureStage::SignedVerified,
            now(NOW + 100),
        ),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        task.record_signature(
            unknown_digest,
            Revision(2),
            sig.clone(),
            BridgePreviewSignatureStage::Frozen,
            now(NOW + 200),
        ),
        ProcessResult::Completed(_)
    ));
    let unknown = match task.outcome(
        unknown_digest,
        Revision(3),
        BridgePreviewOutcome::Unknown,
        now(NOW + 300),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("unknown outcome failed: {other:?}"),
    };
    assert!(matches!(
        unknown.state(),
        BridgePreviewState::Unknown { signature: Some(stored), observed_at }
            if *stored == sig && *observed_at == now(NOW + 300)
    ));
    let retained = match BridgePreviewTask::new(&LocalStore::new(&temp.path))
        .load(unknown_digest, now(EXPIRES + 60_000))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("unknown preview must stay queryable: {other:?}"),
    };
    assert_eq!(retained, unknown);
    assert!(preview_path(&temp.path, unknown_digest).exists());
    assert_not_completed_preview(task.outcome(
        unknown_digest,
        Revision(4),
        BridgePreviewOutcome::Failed,
        now(NOW + 400),
    ));
    assert_not_completed_preview(task.outcome(
        unknown_digest,
        Revision(4),
        BridgePreviewOutcome::Confirmed {
            tx: evm_tx(route.source(), 6),
        },
        now(NOW + 400),
    ));

    // Failed before signing keeps no signature.
    let failed_digest = digest(0x45);
    let failed_record = preview_record(
        failed_digest,
        "transfer-preview-failed",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&failed_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(failed_record)
    );
    assert!(matches!(
        task.claim(failed_digest, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    let failed = match task.outcome(
        failed_digest,
        Revision(1),
        BridgePreviewOutcome::Failed,
        now(NOW + 100),
    ) {
        ProcessResult::Completed(record) => record,
        other => panic!("failed outcome failed: {other:?}"),
    };
    assert!(matches!(
        failed.state(),
        BridgePreviewState::Failed { signature: None, failed_at }
            if *failed_at == now(NOW + 100)
    ));
}

#[test]
fn preview_corruption_version_symlink_half_write_and_restart_claim_reject() {
    let temp = TempDir::new("preview-integrity");
    let store = temp.store();
    let task = BridgePreviewTask::new(&store);
    let d = digest(0x51);
    let available = preview_record(
        d,
        "transfer-preview-integrity",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available.clone())
    );
    let file = preview_path(&temp.path, d);
    let original = fs::read(&file).unwrap();

    // Symlinked record file is rejected and target untouched.
    let backup = temp.path.join("preview-backup.json");
    fs::rename(&file, &backup).unwrap();
    symlink(&backup, &file).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    assert_eq!(fs::read(&backup).unwrap(), original);
    fs::remove_file(&file).unwrap();
    fs::rename(&backup, &file).unwrap();

    // Symlinked namespace directory is rejected.
    let dir_backup = temp.path.join("previews-backup");
    fs::rename(previews_root(&temp.path), &dir_backup).unwrap();
    symlink(&dir_backup, previews_root(&temp.path)).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    assert_refused_preview(
        task.claim(d, Revision::INITIAL, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    fs::remove_file(previews_root(&temp.path)).unwrap();
    fs::rename(&dir_backup, previews_root(&temp.path)).unwrap();

    // Wrong directory/file modes and symlinked lock are rejected.
    fs::set_permissions(previews_dir(&temp.path), fs::Permissions::from_mode(0o755)).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::set_permissions(previews_dir(&temp.path), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let lock_backup = temp.path.join("preview-lock-backup");
    fs::rename(preview_lock(&temp.path), &lock_backup).unwrap();
    symlink(&lock_backup, preview_lock(&temp.path)).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::remove_file(preview_lock(&temp.path)).unwrap();
    fs::rename(&lock_backup, preview_lock(&temp.path)).unwrap();

    // Corrupt half-write, unknown version and wrong digest path are refused.
    fs::write(&file, &original[..original.len() / 2]).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingCorrupt);
    let wrong_version = String::from_utf8(original.clone())
        .unwrap()
        .replace("bridge-preview/v1", "bridge-preview/v2");
    fs::write(&file, wrong_version.as_bytes()).unwrap();
    assert_refused_preview(task.load(d, now(NOW)), SafeErrorCode::SettingInvalidVersion);
    let other = digest(0x52);
    let other_record = preview_record(
        other,
        "transfer-preview-other",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&other_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(other_record)
    );
    fs::write(&file, &original).unwrap();
    fs::write(preview_path(&temp.path, other), &original).unwrap();
    assert_refused_preview(task.load(other, now(NOW)), SafeErrorCode::SettingCorrupt);
    fs::write(&file, &original).unwrap();

    // Claim once, reopen, and prove a restart cannot re-claim or mutate it.
    let claimed = match task.claim(d, Revision::INITIAL, now(NOW)) {
        ProcessResult::Completed(record) => record,
        other => panic!("claim failed: {other:?}"),
    };
    let reopened = LocalStore::new(&temp.path);
    let reopened_task = BridgePreviewTask::new(&reopened);
    let after_claim = fs::read(&file).unwrap();
    assert_eq!(
        reopened_task.load(d, now(NOW + 100)),
        ProcessResult::Completed(claimed.clone())
    );
    assert_not_completed_preview(reopened_task.claim(d, Revision(1), now(NOW + 100)));
    assert_refused_preview(
        reopened_task.claim(d, Revision::INITIAL, now(NOW + 100)),
        SafeErrorCode::WriteConflict,
    );
    assert_eq!(fs::read(&file).unwrap(), after_claim);

    // A blocked namespace never overwrites the existing preview.
    let blocked = TempDir::new("preview-blocked");
    let blocked_root = blocked.path.join("not-a-directory");
    fs::write(&blocked_root, b"file").unwrap();
    let blocked_store = LocalStore::new(&blocked_root);
    let blocked_task = BridgePreviewTask::new(&blocked_store);
    assert_not_completed_preview(blocked_task.create(&available, Revision::INITIAL, now(NOW)));
}

#[test]
fn cross_process_bridge_claim_child() {
    let Ok(root) = std::env::var("UNICLAVIGER_BRIDGE_RACE_CHILD_ROOT") else {
        return;
    };
    let digest_text = std::env::var("UNICLAVIGER_BRIDGE_RACE_CHILD_DIGEST").unwrap();
    let ready = std::env::var("UNICLAVIGER_BRIDGE_RACE_CHILD_READY").unwrap();
    let go = std::env::var("UNICLAVIGER_BRIDGE_RACE_CHILD_GO").unwrap();
    let d = BridgeDigest::parse_hex(&digest_text).unwrap();
    let store = LocalStore::new(root);
    let task = BridgePreviewTask::new(&store);
    fs::write(&ready, b"ready").unwrap();
    let mut started = false;
    for _ in 0..2_000 {
        if Path::new(&go).exists() {
            started = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(started, "race start barrier was not released");
    match task.claim(d, Revision::INITIAL, now(NOW)) {
        ProcessResult::Completed(record) => assert_eq!(record.revision(), Revision(1)),
        other => panic!("claim did not win: {other:?}"),
    }
}

#[test]
fn preview_two_processes_racing_to_claim_have_exactly_one_winner() {
    let temp = TempDir::new("preview-race");
    let store = temp.store();
    let task = BridgePreviewTask::new(&store);
    let d = digest(0x61);
    let available = preview_record(
        d,
        "transfer-race",
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(
        task.create(&available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let exe = std::env::current_exe().unwrap();
    let ready_one = temp.path.join("ready-one");
    let ready_two = temp.path.join("ready-two");
    let go = temp.path.join("go");
    let spawn = |ready: &Path| {
        Command::new(&exe)
            .arg("--exact")
            .arg("cross_process_bridge_claim_child")
            .arg("--nocapture")
            .env("UNICLAVIGER_BRIDGE_RACE_CHILD_ROOT", &temp.path)
            .env("UNICLAVIGER_BRIDGE_RACE_CHILD_DIGEST", d.to_hex())
            .env("UNICLAVIGER_BRIDGE_RACE_CHILD_READY", ready)
            .env("UNICLAVIGER_BRIDGE_RACE_CHILD_GO", &go)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut first = spawn(&ready_one);
    let mut second = spawn(&ready_two);
    let mut both_ready = false;
    for _ in 0..2_000 {
        if ready_one.exists() && ready_two.exists() {
            both_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(both_ready, "child processes did not reach the barrier");
    fs::write(&go, b"go").unwrap();
    let first_status = first.wait().unwrap();
    let second_status = second.wait().unwrap();
    let successes = [first_status.success(), second_status.success()]
        .into_iter()
        .filter(|success| *success)
        .count();
    assert_eq!(
        successes, 1,
        "exactly one process must win the bridge claim; statuses {first_status:?} {second_status:?}"
    );

    let reopened = LocalStore::new(&temp.path);
    let stored = match BridgePreviewTask::new(&reopened).load(d, now(NOW + 100)) {
        ProcessResult::Completed(record) => record,
        other => panic!("claimed bridge preview must persist: {other:?}"),
    };
    assert_eq!(stored.revision(), Revision(1));
    assert!(matches!(stored.state(), BridgePreviewState::Claimed { .. }));
    assert_not_completed_preview(BridgePreviewTask::new(&reopened).claim(
        d,
        Revision(1),
        now(NOW + 100),
    ));
}

#[test]
fn bridge_tasks_connect_only_by_checked_transfer_id_and_step_digest() {
    let temp = TempDir::new("linkage");
    let store = temp.store();
    let record_task = BridgeRecordTask::new(&store);
    let preview_task = BridgePreviewTask::new(&store);

    let id = "transfer-link";
    let route = eth_to_sol();
    let step_digest = digest(0x71);
    let record = BridgeTransferRecord::new(
        transfer_id(id),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnSimulated,
        BridgeNextStep::Burn,
        None,
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::Simulated,
            None,
            Some(step_digest),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        vec![LastKnownFact::new("lastStatus", "burn_simulated", timestamp(1_000)).unwrap()],
        timestamp(NOW),
    )
    .unwrap();
    assert_eq!(
        record_task.run(record.clone(), Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(record.clone())
    );

    // Record step digest resolves to a preview record carrying the same
    // transfer id and step; before creation it is explicitly unavailable.
    let linked = preview_record(
        step_digest,
        id,
        BridgeWriteStep::Burn,
        Revision::INITIAL,
        BridgePreviewState::Available,
    );
    assert_eq!(linked.digest(), step_digest);
    assert_eq!(linked.transfer_id(), &transfer_id(id));
    assert_eq!(linked.step(), BridgeWriteStep::Burn);
    assert!(matches!(
        preview_task.load(step_digest, now(NOW)),
        ProcessResult::Unavailable(_)
    ));
    assert_eq!(
        preview_task.create(&linked, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(linked.clone())
    );

    // The preview task cannot modify the durable record, and the record task
    // cannot modify the preview namespace.
    let record_bytes = fs::read(record_path(&temp.path, id)).unwrap();
    let preview_bytes = fs::read(preview_path(&temp.path, step_digest)).unwrap();
    assert!(matches!(
        preview_task.claim(step_digest, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    assert_eq!(fs::read(record_path(&temp.path, id)).unwrap(), record_bytes);
    assert_eq!(
        record_task.load(&transfer_id(id), now(NOW)),
        ProcessResult::Completed((Revision(1), record))
    );
    assert_ne!(
        fs::read(preview_path(&temp.path, step_digest)).unwrap(),
        preview_bytes
    );

    // A preview with a different transfer id under the claimed digest is not
    // accepted as a replacement.
    let wrong_transfer = preview_record(
        step_digest,
        "transfer-other",
        BridgeWriteStep::Burn,
        Revision(1),
        BridgePreviewState::Claimed {
            claimed_at: now(NOW + 100),
        },
    );
    assert_not_completed_preview(preview_task.run(wrong_transfer, Revision(1), now(NOW + 100)));
    // Missing record for a different id stays unavailable, never guessed.
    assert!(matches!(
        record_task.load(&transfer_id("transfer-missing"), now(NOW)),
        ProcessResult::Unavailable(_)
    ));
}

#[test]
fn uncommitted_simulated_step_digest_pointer_may_change_after_failure_but_unknown_is_immutable() {
    let temp = TempDir::new("record-pointer");
    let store = temp.store();
    let task = BridgeRecordTask::new(&store);
    let id = transfer_id("transfer-pointer");
    let route = eth_to_sol();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let record_with = |burn_state: BridgeStepState, status, burn_digest: BridgeDigest, at: i64| {
        BridgeTransferRecord::new(
            id.clone(),
            route,
            RequestId("request-0001".to_string()),
            payer_for(route),
            recipient_for(route),
            amount,
            BridgeMode::Standard,
            UsdcFee::ZERO,
            status,
            BridgeNextStep::Burn,
            None,
            None,
            None,
            step_record(
                BridgeWriteStep::Approve,
                BridgeStepState::Skipped,
                None,
                None,
            ),
            BridgeStepRecord::new(BridgeWriteStep::Burn, burn_state, None, Some(burn_digest))
                .unwrap(),
            step_record(
                BridgeWriteStep::Receive,
                BridgeStepState::NotStarted,
                None,
                None,
            ),
            Vec::new(),
            timestamp(at),
        )
        .unwrap()
    };
    let simulated = record_with(
        BridgeStepState::Simulated,
        BridgeTransferStatus::BurnSimulated,
        digest(0x01),
        NOW,
    );
    assert!(matches!(
        task.run(simulated, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    // Failed/rejected step may point to a fresh preview digest after explicit
    // re-simulation; preview files themselves stay immutable.
    let rejected = record_with(
        BridgeStepState::Rejected,
        BridgeTransferStatus::BurnFailed,
        digest(0x01),
        NOW + 10,
    );
    assert!(matches!(
        task.run(rejected, Revision(1), now(NOW + 10)),
        ProcessResult::Completed(_)
    ));
    let resimulated = record_with(
        BridgeStepState::Simulated,
        BridgeTransferStatus::BurnSimulated,
        digest(0x02),
        NOW + 20,
    );
    assert!(matches!(
        task.run(resimulated, Revision(2), now(NOW + 20)),
        ProcessResult::Completed(_)
    ));
    let (_, loaded) = match task.load(&id, now(NOW + 20)) {
        ProcessResult::Completed(value) => value,
        other => panic!("load failed: {other:?}"),
    };
    assert_eq!(loaded.burn().step_digest(), Some(digest(0x02)));

    // Unknown keeps its original digest immutable.
    let unknown = burn_unknown_record("transfer-pointer-unknown", NOW);
    let unknown_id = transfer_id("transfer-pointer-unknown");
    assert!(matches!(
        task.run(unknown, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(_)
    ));
    let route = eth_to_sol();
    let changed_unknown = BridgeTransferRecord::new(
        unknown_id.clone(),
        route,
        RequestId("request-0001".to_string()),
        payer_for(route),
        recipient_for(route),
        UsdcAmount::new(100_000_000).unwrap(),
        BridgeMode::Standard,
        UsdcFee::ZERO,
        BridgeTransferStatus::BurnUnknown,
        BridgeNextStep::CheckStatus,
        Some(evm_tx(route.source(), 6)),
        None,
        None,
        step_record(
            BridgeWriteStep::Approve,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        step_record(
            BridgeWriteStep::Burn,
            BridgeStepState::SubmitUnknown,
            Some(evm_tx(route.source(), 6)),
            Some(digest(0x03)),
        ),
        step_record(
            BridgeWriteStep::Receive,
            BridgeStepState::NotStarted,
            None,
            None,
        ),
        burn_unknown_record("transfer-pointer-unknown", NOW)
            .last_known()
            .to_vec(),
        timestamp(NOW + 10),
    )
    .unwrap();
    assert_refused_record(
        task.run(changed_unknown, Revision(1), now(NOW + 10)),
        SafeErrorCode::ContractViolation,
    );
}
