#!/usr/bin/env python3
"""Validate the read-only Iris HTTP capture fixtures under fixtures/iris-http/.

Checks offline with the Python standard library only:
- manifest schema and required capture entries;
- every raw capture exists, its SHA-256 matches, and it is non-empty;
- provenance fields are present (method, endpoint path, query transactionHash,
  response status/content type, request headers, expected classification);
- no secret/credential markers or authorization headers appear in any capture;
- the real pending capture has the real pending_confirmations shape and the
  ready capture has a complete status with message and attestation fields.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "fixtures" / "iris-http"
FORBIDDEN_TEXT_MARKERS = [
    "-----BEGIN",
    "PRIVATE KEY-----",
    "Authorization:",
    "Bearer ",
    "sk_live_",
    "api_key=",
    "apikey=",
    "Set-Cookie:",
    "__cf_bm=",
]
FORBIDDEN_FIELDS = {"authorization", "cookie", "cookies", "credential", "credentials", "apikey", "secret"}

errors: list[str] = []


def require(cond: bool, message: str) -> None:
    if not cond:
        errors.append(message)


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
        print("FAIL: missing fixtures/iris-http/manifest.json")
        return 1
    manifest = json.loads(manifest_path.read_text())
    require(manifest.get("schemaVersion") == "iris-http-capture/v1", "schemaVersion mismatch")
    require(manifest.get("sourceBase") == "https://iris-api.circle.com", "sourceBase mismatch")
    require(bool(manifest.get("capturedAt")), "capturedAt required")
    policy = manifest.get("secretPolicy", {})
    for key in ("containsSecrets", "containsCredentials", "containsAuthorizationHeaders"):
        require(policy.get(key) is False, f"secretPolicy.{key} must be false")
    scan(manifest, "manifest")

    captures = manifest.get("captures")
    require(isinstance(captures, list) and len(captures) == 3, "expected 3 captures")
    if not isinstance(captures, list):
        print("\n".join(f"FAIL: {error}" for error in errors))
        return 1
    ids = set()
    listed = set()
    for capture in captures:
        cid = capture.get("id")
        require(isinstance(cid, str) and cid, "capture id missing")
        if isinstance(cid, str):
            require(cid not in ids, f"duplicate capture id {cid}")
            ids.add(cid)
        rel = capture.get("path")
        require(isinstance(rel, str) and rel.startswith("raw/"), f"{cid}: path must be under raw/")
        if not isinstance(rel, str):
            continue
        listed.add(rel)
        path = FIXTURE / rel
        require(path.is_file(), f"{cid}: missing capture {rel}")
        if not path.is_file():
            continue
        raw = path.read_bytes()
        require(len(raw) > 0, f"{cid}: empty capture")
        require(capture.get("sha256") == hashlib.sha256(raw).hexdigest(), f"{cid}: sha256 mismatch")
        require(isinstance(capture.get("httpStatus"), int), f"{cid}: httpStatus must be int")
        require(isinstance(capture.get("contentType"), str) and capture["contentType"], f"{cid}: contentType required")
        require(capture.get("method") == "GET", f"{cid}: method must be GET")
        require(capture.get("endpointPath") == "/v2/messages/5", f"{cid}: endpointPath mismatch")
        query = capture.get("query", {})
        require(isinstance(query.get("transactionHash"), str) and len(query["transactionHash"]) >= 64, f"{cid}: query transactionHash missing")
        require(isinstance(capture.get("requestHeaders"), dict), f"{cid}: requestHeaders provenance missing")
        expected = capture.get("expected", {})
        require(isinstance(expected.get("classification"), str), f"{cid}: expected classification missing")
        text = raw.decode("utf-8", errors="replace")
        for marker in FORBIDDEN_TEXT_MARKERS:
            require(marker not in text, f"{cid}: forbidden marker {marker!r} in raw capture")
        # No full URLs with credentials/query secrets in raw captures or provenance values.
        require("http://" not in text and "https://" not in text, f"{cid}: raw capture must not embed URLs")
        scan(capture, str(cid))
        if cid == "iris.cloudflare-block-403-1010":
            require(capture["httpStatus"] == 403, "403 capture status mismatch")
            require(text.strip() == "error code: 1010", "403 capture body mismatch")
            require(expected.get("failureCategory") == "iris_http_error", "403 capture category mismatch")
            require(expected.get("diagnosticHttpStatus") == 403, "403 capture diagnostic status mismatch")
            require(expected.get("reasonCode") == "source_unavailable", "403 capture reason mismatch")
        elif cid == "iris.attestation.ready-real":
            require(capture["httpStatus"] == 200, "ready capture status mismatch")
            payload = json.loads(text)
            messages = payload.get("messages", [])
            require(len(messages) == 1, "ready capture must have one message")
            if messages:
                require(messages[0].get("status") == "complete", "ready capture status mismatch")
                require(isinstance(messages[0].get("message"), str), "ready capture message missing")
                require(isinstance(messages[0].get("attestation"), str) and messages[0]["attestation"].startswith("0x"), "ready capture attestation missing")
            require(expected.get("classification") == "ready", "ready capture expected classification mismatch")
            require(isinstance(expected.get("messageId"), str) and len(expected["messageId"]) == 64, "ready capture expected messageId mismatch")
        elif cid == "iris.attestation.pending-real":
            require(capture["httpStatus"] == 200, "pending capture status mismatch")
            payload = json.loads(text)
            messages = payload.get("messages", [])
            require(len(messages) == 1, "pending capture must have one message")
            if messages:
                require(messages[0].get("status") in ("pending", "pending_confirmations"), "pending capture status mismatch")
                require(messages[0].get("message") is None, "pending capture message must be null")
                require(messages[0].get("attestation") in ("PENDING", "pending", None), "pending capture attestation must not be proof bytes")
            require(expected.get("classification") == "pending", "pending capture expected classification mismatch")
        else:
            errors.append(f"unexpected capture id {cid}")

    evidence = manifest.get("readOnlyStatusEvidence")
    require(isinstance(evidence, dict), "readOnlyStatusEvidence required")
    if isinstance(evidence, dict):
        require(evidence.get("path") == "evidence/mainnet-status-ready.json", "evidence path mismatch")
        evidence_path = FIXTURE / str(evidence.get("path"))
        require(evidence_path.is_file(), "missing evidence file")
        if evidence_path.is_file():
            data = evidence_path.read_bytes()
            require(evidence.get("sha256") == hashlib.sha256(data).hexdigest(), "evidence sha256 mismatch")
            text = data.decode("utf-8", errors="replace")
            for marker in FORBIDDEN_TEXT_MARKERS:
                require(marker not in text, f"forbidden marker {marker!r} in evidence")
            payload = json.loads(text)
            require(payload.get("transferStatus") == "attestation_ready", "evidence transferStatus mismatch")
            require((payload.get("attestation") or {}).get("status") == "ready", "evidence attestation status mismatch")
            require(payload.get("error") is None, "evidence error must be null")
            require(payload.get("messageId") == "13e52cb24603a6849166b6bc24b611a0069cd5b22ae9b1d71a77b6077a8aec6d", "evidence messageId mismatch")
            require("signer" not in evidence.get("command", ""), "evidence command must be read-only")

    actual_raw = {f"raw/{path.name}" for path in (FIXTURE / "raw").glob("*") if path.is_file()}
    require(listed == actual_raw, f"raw capture set mismatch: missing={sorted(actual_raw - listed)} extra={sorted(listed - actual_raw)}")

    if errors:
        for error in errors:
            print(f"FAIL: {error}")
        return 1
    print(f"ok: {len(captures)} real Iris HTTP captures and read-only status evidence verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
