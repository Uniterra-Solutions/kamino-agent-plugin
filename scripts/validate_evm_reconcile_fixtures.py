#!/usr/bin/env python3
"""Validate the read-only EVM submit reconcile fixtures under
fixtures/rpc/evm-bridge-reconcile/.

Checks offline with the Python standard library only:
- manifest schema/file hash coverage, vector hash and provenance;
- every raw capture/record exists, is non-empty, and contains no URLs,
  credentials, private keys, complete signed transactions, or calldata;
- real Arbitrum receipts are successful and carry the expected Approval or
  MessageSent log shape; the real Iris capture is pending_confirmations;
- durable-burn/approve record fixtures are de-identified, carry the observed
  per-step transaction hashes, and preserve the legacy top-level burnTx:null
  burn_unknown shape used for reconciliation;
- the reconciled receive-failed record fixture preserves the immutable
  event-template top-level messageId plus the canonical attestedMessageId
  last-known fact without secrets;
- clearly labelled synthetic vectors never claim capture files and preserve
  bounded reverted receipt / not-found / Iris ready / HTTP error shapes.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "fixtures" / "rpc" / "evm-bridge-reconcile"
FORBIDDEN_TEXT_MARKERS = [
    "-----BEGIN",
    "PRIVATE KEY-----",
    "Authorization:",
    "Bearer ",
    "sk_live_",
    "api_key=",
    "apikey=",
    "http://",
    "https://",
    "signedTransaction",
    "eventFrozenSignedBytes",
]
FORBIDDEN_FIELDS = {
    "authorization",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "apikey",
    "secret",
    "privatekey",
    "signedtransaction",
    "rawtransaction",
    "input",
}
APPROVE_TOPIC = "0x8c5be1e5ebec7d5bd14f71427d1e84f3dd0314c0f7b2291e5b200ac8c7c3b925"
MESSAGE_SENT_TOPIC = "0x8c5261668696ce22"
ARBITRUM_USDC = "0xaf88d065e77c8cc2239327c5edb3a432268e5831"
TOKEN_MESSENGER = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d"
MESSAGE_TRANSMITTER = "0x81d40f21f12a8f0e3252bccb954d722d4c464b64"

errors: list[str] = []


def require(cond: bool, message: str) -> None:
    if not cond:
        errors.append(message)


def canon(obj) -> bytes:
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def scan(obj, where: str) -> None:
    if isinstance(obj, dict):
        for key, value in obj.items():
            norm = "".join(ch for ch in key.lower() if ch.isalnum())
            require(norm not in FORBIDDEN_FIELDS, f"forbidden field {key!r} at {where}")
            scan(value, f"{where}.{key}")
    elif isinstance(obj, list):
        for index, value in enumerate(obj):
            scan(value, f"{where}[{index}]")
    elif isinstance(obj, str):
        for marker in FORBIDDEN_TEXT_MARKERS:
            require(marker not in obj, f"forbidden marker {marker!r} at {where}")


def main() -> int:
    manifest_path = FIXTURE / "manifest.json"
    if not manifest_path.is_file():
        print("FAIL: missing fixtures/rpc/evm-bridge-reconcile/manifest.json")
        return 1
    manifest = json.loads(manifest_path.read_text())
    require(manifest.get("schemaVersion") == 1, "manifest schemaVersion mismatch")
    require(manifest.get("fixtureSet") == "evm-bridge-reconcile", "manifest fixtureSet mismatch")
    require(manifest.get("secretMaterial") is False, "manifest secretMaterial must be false")
    require(isinstance(manifest.get("capturedAt"), str) and manifest["capturedAt"], "capturedAt required")
    capture = manifest.get("capture", {})
    require(capture.get("network") == "arbitrum-one", "network must be arbitrum-one")
    require(capture.get("chainId") == 42161, "chainId must be 42161")
    require(capture.get("cctpDomain") == 3, "cctpDomain must be 3")
    require(isinstance(capture.get("sources"), list) and capture["sources"], "capture sources required")
    scan(manifest, "manifest")

    listed = {entry["path"]: entry["sha256"] for entry in manifest.get("files", [])}
    actual = {
        str(p.relative_to(FIXTURE))
        for folder in ("raw", "records")
        for p in (FIXTURE / folder).glob("*")
        if p.is_file()
    }
    require(set(listed) == actual, f"fixture file set mismatch: missing={sorted(actual - set(listed))} extra={sorted(set(listed) - actual)}")
    for rel, expected in listed.items():
        path = FIXTURE / rel
        require(path.is_file(), f"missing fixture {rel}")
        if not path.is_file():
            continue
        raw = path.read_bytes()
        require(len(raw) > 0, f"{rel}: empty fixture")
        require(expected == sha256_hex(raw), f"{rel}: sha256 mismatch")
        text = raw.decode("utf-8", errors="replace")
        for marker in FORBIDDEN_TEXT_MARKERS:
            require(marker not in text, f"{rel}: forbidden marker {marker!r}")
        scan(json.loads(text), rel)

    vector_entry = manifest.get("vectorFile", {})
    vectors_path = FIXTURE / "vectors.json"
    require(vectors_path.is_file(), "missing vectors.json")
    require(vector_entry.get("path") == "vectors.json", "vectorFile path mismatch")
    if vectors_path.is_file():
        require(vector_entry.get("sha256") == sha256_hex(vectors_path.read_bytes()), "vectors.json sha256 mismatch")
        vectors = json.loads(vectors_path.read_text())
        require(vectors.get("schemaVersion") == 1, "vectors schemaVersion mismatch")
        require(vectors.get("fixtureSet") == "evm-bridge-reconcile", "vectors fixtureSet mismatch")
        seen = set()
        expected_ids = {
            "evm.reconcile.receipt.reverted",
            "evm.reconcile.receipt.not_found",
            "iris.reconcile.ready",
            "iris.reconcile.http_403",
        }
        for vector in vectors.get("vectors", []):
            vid = vector.get("id")
            require(isinstance(vid, str) and vid, "vector id missing")
            require(vid not in seen, f"duplicate vector id {vid}")
            seen.add(vid)
            origin = vector.get("origin", {})
            value = vector.get("value")
            require(isinstance(origin, dict), f"{vid}: origin required")
            require(isinstance(value, (dict, list)), f"{vid}: value must be object/list")
            require(origin.get("sha256") == sha256_hex(canon(value)), f"{vid}: canonical value sha256 mismatch")
            require(vector.get("label") == "synthetic", f"{vid}: must be labelled synthetic")
            require(origin.get("kind") == "synthetic-generated", f"{vid}: synthetic origin kind mismatch")
            require("captureFile" not in origin and "captureSha256" not in origin, f"{vid}: synthetic must not claim capture")
            scan(value, str(vid))
        require(seen == expected_ids, f"vector id set mismatch: {sorted(seen)}")
        reverted = next(v for v in vectors["vectors"] if v["id"] == "evm.reconcile.receipt.reverted")["value"]
        require(reverted["result"]["status"] == "0x0", "reverted vector status mismatch")
        require(reverted["result"]["logs"] == [], "reverted vector must have empty logs")
        not_found = next(v for v in vectors["vectors"] if v["id"] == "evm.reconcile.receipt.not_found")["value"]
        require(not_found["result"] is None, "not-found vector result must be null")
        ready = next(v for v in vectors["vectors"] if v["id"] == "iris.reconcile.ready")["value"]
        require(ready["messages"][0]["status"] == "complete", "ready vector status mismatch")
        require(ready["messages"][0]["attestation"].startswith("0x"), "ready vector attestation missing")
        err = next(v for v in vectors["vectors"] if v["id"] == "iris.reconcile.http_403")["value"]
        require(err["status"] == 403 and "1010" in err["body"], "http 403 vector mismatch")

    findings = capture.get("findings", {})
    approve_tx = findings.get("approveTx")
    burn_tx = findings.get("burnTx")
    require(isinstance(approve_tx, str) and approve_tx.startswith("0x"), "approveTx finding required")
    require(isinstance(burn_tx, str) and burn_tx.startswith("0x"), "burnTx finding required")
    require(findings.get("burnRecordTopLevelBurnTx") is None, "burn record top-level burnTx finding must be null")
    require(findings.get("irisStatus") == "pending_confirmations", "iris pending finding mismatch")
    require(findings.get("irisReadyStatus") == "complete", "iris ready finding mismatch")
    require(findings.get("irisReadyCanonicalMessageId") == "ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7", "iris ready canonical id mismatch")
    require(isinstance(capture.get("readyCapturedAt"), str) and capture["readyCapturedAt"], "readyCapturedAt required")

    approve_raw = json.loads((FIXTURE / "raw/arbitrum-receipt-approve.json").read_text())
    approve = approve_raw.get("result", {})
    require(approve.get("transactionHash") == approve_tx, "approve receipt hash mismatch")
    require(approve.get("status") == "0x1", "approve receipt status mismatch")
    approval_logs = [
        log
        for log in approve.get("logs", [])
        if log.get("address", "").lower() == ARBITRUM_USDC
        and log.get("topics", [None])[0] == APPROVE_TOPIC
        and len(log.get("topics", [])) == 3
        and log["topics"][2].lower().endswith(TOKEN_MESSENGER[2:])
        and isinstance(log.get("data"), str)
        and len(log["data"]) == 66
    ]
    require(len(approval_logs) == 1, "approve receipt must carry one native-USDC Approval log for the CCTP spender")

    burn_raw = json.loads((FIXTURE / "raw/arbitrum-receipt-burn.json").read_text())
    burn = burn_raw.get("result", {})
    require(burn.get("transactionHash") == burn_tx, "burn receipt hash mismatch")
    require(burn.get("status") == "0x1", "burn receipt status mismatch")
    message_logs = [
        log
        for log in burn.get("logs", [])
        if log.get("address", "").lower() == MESSAGE_TRANSMITTER
        and log.get("topics", [None])[0].startswith(MESSAGE_SENT_TOPIC)
    ]
    require(len(message_logs) == 1, "burn receipt must carry one MessageSent log")
    if len(message_logs) == 1:
        data = bytes.fromhex(message_logs[0]["data"][2:])
        require(len(data) >= 64, "burn MessageSent data too short")
        offset = int.from_bytes(data[24:32], "big")
        length = int.from_bytes(data[offset + 24 : offset + 32], "big")
        raw_message = data[offset + 32 : offset + 32 + length]
        require(offset == 32 and length == 376 and len(raw_message) == 376, "burn MessageSent ABI message length mismatch")
        require(int.from_bytes(raw_message[0:4], "big") == 1, "burn CCTP message version mismatch")
        require(int.from_bytes(raw_message[4:8], "big") == 3, "burn source domain mismatch")
        require(int.from_bytes(raw_message[8:12], "big") == 5, "burn destination domain mismatch")

    iris = json.loads((FIXTURE / "raw/iris-messages-3-burn-pending.json").read_text())
    messages = iris.get("messages", [])
    require(isinstance(messages, list) and len(messages) == 1, "Iris pending capture must have one message")
    if messages:
        require(messages[0].get("status") == "pending_confirmations", "Iris capture status mismatch")
        require(messages[0].get("attestation") == "PENDING", "Iris capture attestation mismatch")
        require(messages[0].get("message") is None, "Iris pending capture message must be null")
    require(iris.get("sourceTxHash") == burn_tx, "Iris capture sourceTxHash mismatch")

    iris_ready = json.loads((FIXTURE / "raw/iris-messages-3-burn-ready.json").read_text())
    ready_messages = iris_ready.get("messages", [])
    require(isinstance(ready_messages, list) and len(ready_messages) == 1, "Iris ready capture must have one message")
    if ready_messages:
        ready_entry = ready_messages[0]
        require(ready_entry.get("status") == "complete", "Iris ready capture status mismatch")
        require(ready_entry.get("attestation", "").startswith("0x"), "Iris ready capture attestation missing")
        require((len(ready_entry.get("attestation", "")) - 2) % 130 == 0, "Iris ready proof length mismatch")
        ready_raw = bytes.fromhex(ready_entry["message"][2:])
        require(len(ready_raw) == 376, "Iris ready message length mismatch")
        require(ready_raw[0:12] == raw_message[0:12], "Iris ready header prefix mismatch")
        require(ready_raw[44:144] == raw_message[44:144], "Iris ready immutable header mismatch")
        require(ready_raw[148:] == raw_message[148:], "Iris ready body mismatch")
        require(ready_raw[12:44].hex() == messages[0]["eventNonce"][2:], "Iris ready canonical nonce mismatch")
        require(int.from_bytes(ready_raw[140:144], "big") == 2000, "Iris ready min finality mismatch")
        require(int.from_bytes(ready_raw[144:148], "big") == 2000, "Iris ready executed finality mismatch")
        require(ready_raw != raw_message, "Iris ready canonical message must fill placeholders")
    require(iris_ready.get("sourceTxHash") == burn_tx, "Iris ready capture sourceTxHash mismatch")

    burn_record_doc = json.loads((FIXTURE / "records/burn-unknown.json").read_text())
    burn_record = burn_record_doc.get("record", {})
    require(burn_record.get("status") == "burn_unknown", "burn record status mismatch")
    require(burn_record.get("nextStep") == "check_status", "burn record nextStep mismatch")
    require(burn_record.get("burnTx") is None, "burn record top-level burnTx must be null")
    require(burn_record.get("messageId") is None, "burn record messageId must be null")
    require(burn_record.get("burn", {}).get("state") == "submit_unknown", "burn step state mismatch")
    require(burn_record.get("burn", {}).get("tx", {}).get("kind", {}).get("value") == burn_tx, "burn step tx mismatch")
    require(burn_record.get("approve", {}).get("state") == "skipped", "burn record approve must be skipped")
    require(burn_record.get("lastKnown") == [], "burn record lastKnown must be empty in capture")

    approve_record_doc = json.loads((FIXTURE / "records/approve-unknown.json").read_text())
    approve_record = approve_record_doc.get("record", {})
    require(approve_record.get("status") == "manual_intervention", "approve record status mismatch")
    require(approve_record.get("nextStep") == "manual_intervention", "approve record nextStep mismatch")
    require(approve_record.get("burnTx") is None, "approve record top-level burnTx must be null")
    require(approve_record.get("approve", {}).get("state") == "submit_unknown", "approve step state mismatch")
    require(approve_record.get("approve", {}).get("tx", {}).get("kind", {}).get("value") == approve_tx, "approve step tx mismatch")
    require(approve_record.get("burn", {}).get("state") == "not_started", "approve record burn must be not_started")

    receive_record_doc = json.loads((FIXTURE / "records/receive-failed-attested.json").read_text())
    receive_record = receive_record_doc.get("record", {})
    require(receive_record.get("status") == "receive_failed", "receive record status mismatch")
    require(receive_record.get("nextStep") == "receive", "receive record nextStep mismatch")
    require(receive_record.get("burnTx", {}).get("kind", {}).get("value") == burn_tx, "receive record burnTx mismatch")
    require(
        receive_record.get("messageId")
        == "da7968b5107c1afc6389f904fe036fe4815dfcc6f0287db96c196742358e054c",
        "receive record top-level event-template messageId mismatch",
    )
    attested = [
        fact
        for fact in receive_record.get("lastKnown", [])
        if fact.get("key") == "attestedMessageId"
    ]
    require(
        len(attested) == 1
        and attested[0].get("value")
        == "ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7",
        "receive record canonical attestedMessageId fact mismatch",
    )
    require(receive_record.get("burn", {}).get("state") == "confirmed", "receive record burn must be confirmed")
    require(receive_record.get("receive", {}).get("state") == "failed", "receive record receive must be failed")
    require(receive_record.get("verified") is not None, "receive record verified facts missing")

    if errors:
        for error in errors:
            print(f"FAIL: {error}")
        return 1
    print(
        f"ok: {len(listed)} real read-only reconcile captures/records, "
        f"{len(vectors.get('vectors', []))} synthetic vectors verified"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
