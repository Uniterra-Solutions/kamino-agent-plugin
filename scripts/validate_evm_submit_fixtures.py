#!/usr/bin/env python3
"""Validate the read-only EVM bridge submit diagnostic fixtures under
fixtures/rpc/evm-bridge-submit/.

Checks offline with the Python standard library only:
- manifest schema/file hash coverage and provenance;
- every listed raw capture exists, is non-empty, and contains no URLs,
  credentials, private keys, or complete signed transactions;
- real vectors reference real raw captures and match their canonical value
  SHA-256; synthetic vectors never claim capture files;
- the real read-only Arbitrum capture records at least one block where
  eth_gasPrice was below latest baseFeePerGas;
- the synthetic eth_sendRawTransaction rejection vector preserves a bounded
  JSON-RPC code/message/data envelope for offline classification replay.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "fixtures" / "rpc" / "evm-bridge-submit"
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
}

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
    vectors_path = FIXTURE / "vectors.json"
    if not manifest_path.is_file() or not vectors_path.is_file():
        print("FAIL: missing fixtures/rpc/evm-bridge-submit manifest/vectors")
        return 1
    manifest = json.loads(manifest_path.read_text())
    vectors = json.loads(vectors_path.read_text())
    require(manifest.get("schemaVersion") == 1, "manifest schemaVersion mismatch")
    require(manifest.get("fixtureSet") == "evm-bridge-submit", "manifest fixtureSet mismatch")
    require(manifest.get("secretMaterial") is False, "manifest secretMaterial must be false")
    require(isinstance(manifest.get("capturedAt"), str) and manifest["capturedAt"], "capturedAt required")
    capture = manifest.get("capture", {})
    require(capture.get("network") == "arbitrum-one", "network must be arbitrum-one")
    require(capture.get("chainId") == 42161, "chainId must be 42161")
    require(isinstance(capture.get("sources"), list) and capture["sources"], "capture sources required")
    findings = capture.get("findings", {})
    require(findings.get("gasPriceBelowLatestBaseFeeSamples", 0) >= 1, "real gasPrice-below-baseFee sample required")
    scan(manifest, "manifest")

    listed = {entry["path"]: entry["sha256"] for entry in manifest.get("files", [])}
    actual = {
        str(p.relative_to(FIXTURE))
        for p in (FIXTURE / "raw").glob("*")
        if p.is_file()
    }
    require(set(listed) == actual, f"raw capture set mismatch: missing={sorted(actual - set(listed))} extra={sorted(set(listed) - actual)}")
    for rel, expected in listed.items():
        path = FIXTURE / rel
        require(path.is_file(), f"missing capture {rel}")
        if not path.is_file():
            continue
        raw = path.read_bytes()
        require(len(raw) > 0, f"{rel}: empty capture")
        require(expected == sha256_hex(raw), f"{rel}: sha256 mismatch")
        text = raw.decode("utf-8", errors="replace")
        for marker in FORBIDDEN_TEXT_MARKERS:
            require(marker not in text, f"{rel}: forbidden marker {marker!r}")
        scan(json.loads(text), rel)

    gas = json.loads((FIXTURE / "raw/arbitrum-gas-price-samples.json").read_text())
    below = [
        sample
        for sample in gas.get("samples", [])
        if sample.get("gasPriceBelowBaseFee") is True
    ]
    require(len(below) >= 1, "raw gas-price capture must contain a real below-baseFee sample")
    state = json.loads((FIXTURE / "raw/arbitrum-readonly-state.json").read_text())
    require(int(state[0]["result"], 16) == 42161, "state chainId mismatch")
    err = json.loads((FIXTURE / "raw/arbitrum-readonly-error.json").read_text())
    require(err[0]["error"]["code"] == -32602, "real read-only error code mismatch")

    require(vectors.get("schemaVersion") == 1, "vectors schemaVersion mismatch")
    require(vectors.get("fixtureSet") == "evm-bridge-submit", "vectors fixtureSet mismatch")
    seen_ids = set()
    real_seen = 0
    synthetic_seen = 0
    for vector in vectors.get("vectors", []):
        vid = vector.get("id")
        require(isinstance(vid, str) and vid, "vector id missing")
        if isinstance(vid, str):
            require(vid not in seen_ids, f"duplicate vector id {vid}")
            seen_ids.add(vid)
        origin = vector.get("origin", {})
        value = vector.get("value")
        require(isinstance(origin, dict), f"{vid}: origin required")
        require(isinstance(value, (dict, list)), f"{vid}: value must be object/list")
        require(origin.get("sha256") == sha256_hex(canon(value)), f"{vid}: canonical value sha256 mismatch")
        label = vector.get("label")
        if label == "real":
            real_seen += 1
            require(origin.get("kind") == "public-mainnet-capture", f"{vid}: real kind mismatch")
            require(isinstance(origin.get("capturedAt"), str), f"{vid}: capturedAt required")
            cap = origin.get("captureFile")
            require(isinstance(cap, str) and cap in listed, f"{vid}: real captureFile missing/not listed")
            if isinstance(cap, str) and cap in listed:
                require(origin.get("captureSha256") == listed[cap], f"{vid}: captureSha256 mismatch")
        elif label == "synthetic":
            synthetic_seen += 1
            require(origin.get("kind") == "synthetic-generated", f"{vid}: synthetic kind mismatch")
            require("captureFile" not in origin and "captureSha256" not in origin, f"{vid}: synthetic must not claim capture")
        else:
            errors.append(f"{vid}: invalid label {label!r}")
        scan(value, str(vid))

    require(real_seen >= 3, "expected at least three real read-only vectors")
    require(synthetic_seen >= 1, "expected synthetic submit rejection vector")
    synthetic = next(
        (v for v in vectors.get("vectors", []) if v.get("id") == "evm.submit.rpc_rejected_max_fee_below_base_fee"),
        None,
    )
    require(synthetic is not None, "missing synthetic submit rejection vector")
    if synthetic:
        response = synthetic["value"].get("response", {})
        require(response.get("jsonrpc") == "2.0", "synthetic response jsonrpc mismatch")
        error = response.get("error", {})
        require(error.get("code") == -32000, "synthetic error code mismatch")
        require("max fee per gas" in error.get("message", ""), "synthetic error message mismatch")
        require(isinstance(error.get("data"), str), "synthetic error data must be preserved")

    if errors:
        for error in errors:
            print(f"FAIL: {error}")
        return 1
    print(f"ok: {len(listed)} real read-only EVM captures, {real_seen} real vectors and {synthetic_seen} synthetic vector verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
