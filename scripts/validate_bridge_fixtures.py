#!/usr/bin/env python3
"""Validate the frozen F05 bridge fixture/vector set under fixtures/bridge/.

Checks, fully offline with Python standard library only:
- JSON structure and manifest file SHA-256 coverage;
- every vector has label real|synthetic, a valid origin block, and origin.sha256
  equal to the canonical SHA-256 of its value;
- real captures exist under raw/ and match their recorded source hashes and
  parsed contents; synthetic vectors never carry capture files;
- the three profiles (Ethereum Mainnet chain 1/domain 0, Arbitrum One chain
  42161/domain 3, Solana mainnet-beta domain 5) have the frozen public
  constants and the two EVM profiles are separate and non-interchangeable;
- CCTP quotes cover four routes x Standard/Fast and all required reject cases;
- CCTP V2 burn messages have consistent raw bytes/offsets/Keccak-256 hashes and
  all required malicious mutations;
- synthetic proof attestations verify as secp256k1 ECDSA under the included
  discarded-test-key public key and all required malicious proof cases exist;
- Iris pending/ready/expired/fast-expired/rate-limited samples are present;
- transfer record status/resume/multi-candidate samples are present and
  status/resume never auto re-burns or auto-signs;
- no secret material or forbidden credential/private-key fields are present.
"""

from __future__ import annotations

import base64
import hashlib
import json
import sys
from decimal import Decimal
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRIDGE = ROOT / "fixtures" / "bridge"

ETH_USDC = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48"
ARB_USDC = "0xaf88d065e77c8cc2239327c5edb3a432268e5831"
TM_V2 = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d"
TM_FEES_V2 = "0x71f54f818671cd0d7ea140da213e5c8b5c92a408"
MT_V2 = "0x81d40f21f12a8f0e3252bccb954d722d4c464b64"
MINTER_V2 = "0xfd78ee919681417d192449715b2594ab58f5d002"
MSG_V2 = "0xec546b6b005471ecf012e5af77fbec07e0fd8f78"
USDC_E_ARB = "0xff970a61a04b1ca14834a43f5de4533ebddb5cc8"
SOL_USDC_MINT = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
SOL_TM = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe"
SOL_MT = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC"
TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
ATA_PROGRAM = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"

B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
MASK64 = (1 << 64) - 1

errors: list[str] = []


def check(cond: bool, message: str) -> bool:
    if not cond:
        errors.append(message)
        return False
    return True


def require(cond: bool, message: str) -> None:
    if not cond:
        errors.append(message)


def canon(obj) -> bytes:
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ---- Keccak-256 (original 0x01 padding) ----
RC = [
    0x0000000000000001, 0x0000000000008082, 0x800000000000808A, 0x8000000080008000,
    0x000000000000808B, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
    0x000000000000008A, 0x0000000000000088, 0x0000000080008009, 0x000000008000000A,
    0x000000008000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x000000000000800A, 0x800000008000000A,
    0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
]
ROT = [
    [0, 36, 3, 41, 18],
    [1, 44, 10, 45, 2],
    [62, 6, 43, 15, 61],
    [28, 55, 25, 21, 56],
    [27, 20, 39, 8, 14],
]


def rol64(x: int, n: int) -> int:
    return ((x << n) | (x >> (64 - n))) & MASK64


def keccak_f(a: list[int]) -> None:
    for rc in RC:
        c = [a[x] ^ a[x + 5] ^ a[x + 10] ^ a[x + 15] ^ a[x + 20] for x in range(5)]
        d = [c[(x - 1) % 5] ^ rol64(c[(x + 1) % 5], 1) for x in range(5)]
        for x in range(5):
            for y in range(5):
                a[x + 5 * y] ^= d[x]
        b = [0] * 25
        for x in range(5):
            for y in range(5):
                b[y + 5 * ((2 * x + 3 * y) % 5)] = rol64(a[x + 5 * y], ROT[x][y])
        for x in range(5):
            for y in range(5):
                a[x + 5 * y] = b[x + 5 * y] ^ ((~b[(x + 1) % 5 + 5 * y]) & b[(x + 2) % 5 + 5 * y])
        a[0] ^= rc


def keccak256(data: bytes) -> bytes:
    rate = 136
    st = [0] * 25
    pad = bytearray(data)
    pad.append(0x01)
    while len(pad) % rate:
        pad.append(0)
    pad[-1] ^= 0x80
    for off in range(0, len(pad), rate):
        blk = pad[off:off + rate]
        for i in range(rate // 8):
            st[i] ^= int.from_bytes(blk[i * 8:i * 8 + 8], "little")
        keccak_f(st)
    return b"".join(st[i].to_bytes(8, "little") for i in range(4))


# ---- Base58 / Solana PDA ----
def b58decode(text: str) -> bytes:
    n = 0
    for ch in text:
        if ch not in B58_ALPHABET:
            raise ValueError(f"invalid base58 character {ch!r}")
        n = n * 58 + B58_ALPHABET.index(ch)
    raw = n.to_bytes((n.bit_length() + 7) // 8, "big") if n else b""
    leading = len(text) - len(text.lstrip("1"))
    return b"\x00" * leading + raw


def b58encode(data: bytes) -> str:
    n = int.from_bytes(data, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = B58_ALPHABET[r] + out
    leading = len(data) - len(data.lstrip(b"\x00"))
    return "1" * leading + out


ED_P = 2 ** 255 - 19
ED_D = (-121665 * pow(121666, ED_P - 2, ED_P)) % ED_P


def ed_on_curve(data: bytes) -> bool:
    y = int.from_bytes(data, "little") & ((1 << 255) - 1)
    if y >= ED_P:
        return False
    y2 = y * y % ED_P
    u = (y2 - 1) % ED_P
    v = (ED_D * y2 + 1) % ED_P
    x2 = u * pow(v, ED_P - 2, ED_P) % ED_P
    if x2 == 0:
        return True
    return pow(x2, (ED_P - 1) // 2, ED_P) == 1


def derive_ata(owner: str, mint: str) -> str:
    token_program = b58decode(TOKEN_PROGRAM)
    ata_program = b58decode(ATA_PROGRAM)
    seeds = [b58decode(owner), token_program, b58decode(mint)]
    for bump in range(255, -1, -1):
        h = hashlib.sha256()
        for seed in seeds:
            h.update(seed)
        h.update(bytes([bump]))
        h.update(ata_program)
        h.update(b"ProgramDerivedAddress")
        out = h.digest()
        if not ed_on_curve(out):
            return b58encode(out)
    raise ValueError("no PDA bump found")


# ---- secp256k1 ECDSA verification ----
SEC_P = 2 ** 256 - 2 ** 32 - 977
SEC_N = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141
SEC_G = (
    0x79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798,
    0x483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8,
)


def ec_add(p, q):
    if p is None:
        return q
    if q is None:
        return p
    x1, y1 = p
    x2, y2 = q
    if x1 == x2 and (y1 + y2) % SEC_P == 0:
        return None
    if p == q:
        lam = (3 * x1 * x1) * pow(2 * y1, SEC_P - 2, SEC_P) % SEC_P
    else:
        lam = (y2 - y1) * pow((x2 - x1) % SEC_P, SEC_P - 2, SEC_P) % SEC_P
    x3 = (lam * lam - x1 - x2) % SEC_P
    y3 = (lam * (x1 - x3) - y1) % SEC_P
    return x3, y3


def ec_mul(k: int, p):
    r = None
    while k:
        if k & 1:
            r = ec_add(r, p)
        p = ec_add(p, p)
        k >>= 1
    return r


def parse_pubkey(hextext: str):
    if not isinstance(hextext, str) or not hextext.startswith("0x"):
        return None
    try:
        raw = bytes.fromhex(hextext[2:])
    except ValueError:
        return None
    if len(raw) != 65 or raw[0] != 4:
        return None
    x = int.from_bytes(raw[1:33], "big")
    y = int.from_bytes(raw[33:65], "big")
    if x >= SEC_P or y >= SEC_P:
        return None
    if (y * y - (x * x * x + 7)) % SEC_P != 0:
        return None
    return ((x, y), raw)


def ecdsa_verify(pub_point, message_hash: bytes, sig: bytes) -> bool:
    if len(sig) != 65 or sig[64] not in (27, 28):
        return False
    r = int.from_bytes(sig[:32], "big")
    s = int.from_bytes(sig[32:64], "big")
    if not (1 <= r < SEC_N and 1 <= s < SEC_N):
        return False
    z = int.from_bytes(message_hash, "big") % SEC_N
    w = pow(s, SEC_N - 2, SEC_N)
    u1 = z * w % SEC_N
    u2 = r * w % SEC_N
    point = ec_add(ec_mul(u1, SEC_G), ec_mul(u2, pub_point))
    return point is not None and point[0] % SEC_N == r


# ---- forbidden secret markers ----
FORBIDDEN_FIELD_NAMES = {
    "privatekey", "secretkey", "seckey", "mnemonic", "seed", "seedphrase",
    "passphrase", "password", "apikey", "authorization", "credential",
    "credentials", "keypair", "keystore", "privatekeypem",
}
FORBIDDEN_TEXT_MARKERS = [
    "-----BEGIN", "PRIVATE KEY-----", "Authorization: Bearer", "Bearer ",
    "sk_live_", "api_key=", "apikey=",
]


def scan_secrets(obj, where: str) -> None:
    if isinstance(obj, dict):
        for k, v in obj.items():
            norm = "".join(ch for ch in k.lower() if ch.isalnum())
            if norm in FORBIDDEN_FIELD_NAMES:
                errors.append(f"forbidden secret-like field name {k!r} at {where}")
            scan_secrets(v, f"{where}.{k}")
    elif isinstance(obj, list):
        for i, v in enumerate(obj):
            scan_secrets(v, f"{where}[{i}]")
    elif isinstance(obj, str):
        for marker in FORBIDDEN_TEXT_MARKERS:
            if marker in obj:
                errors.append(f"forbidden secret marker {marker!r} at {where}")


def is_hex(text: str, prefix: str = "0x") -> bool:
    if not isinstance(text, str) or not text.startswith(prefix):
        return False
    body = text[len(prefix):]
    if len(body) % 2:
        return False
    try:
        bytes.fromhex(body)
    except ValueError:
        return False
    return True


def hexbytes(text: str) -> bytes:
    if not is_hex(text):
        raise ValueError(f"not hex: {text!r}")
    return bytes.fromhex(text[2:])


def is_evm_address(text: str) -> bool:
    return is_hex(text) and len(text) == 42


def is_sol_pubkey(text: str) -> bool:
    try:
        return len(b58decode(text)) == 32
    except Exception:
        return False


def evm_addr32(addr: str) -> bytes:
    return bytes.fromhex(addr[2:]).rjust(32, b"\x00")


def bytes32_for_address(addr: str) -> bytes:
    return evm_addr32(addr) if addr.startswith("0x") else b58decode(addr)


def u32(data: bytes, off: int) -> int:
    return int.from_bytes(data[off:off + 4], "big")


def u256(data: bytes, off: int) -> int:
    return int.from_bytes(data[off:off + 32], "big")


def main() -> int:
    # ---------- manifest and file hashes ----------
    manifest_path = BRIDGE / "manifest.json"
    if not manifest_path.is_file():
        print("FAIL: missing fixtures/bridge/manifest.json")
        return 1
    manifest = json.loads(manifest_path.read_text())
    require(manifest.get("schemaVersion") == "bridge-fixtures/v1", "manifest schemaVersion mismatch")
    require(manifest.get("fixtureSet") == "bridge", "manifest fixtureSet mismatch")
    require(manifest.get("plan") == "20261228T1258Z-cross-chain-bridge", "manifest plan mismatch")
    require(manifest.get("task") == "F05", "manifest task mismatch")
    require(manifest.get("contract") is True, "manifest contract must be true")
    require(manifest.get("frozen") is True, "manifest frozen must be true")
    prov = manifest.get("provenancePolicy", {})
    require(prov.get("labels") == ["real", "synthetic"], "manifest provenance labels mismatch")
    require(set(prov.get("realKinds", [])) == {"public-documentation", "public-mainnet-capture"}, "manifest realKinds mismatch")
    require(prov.get("syntheticKinds") == ["synthetic-generated"], "manifest syntheticKinds mismatch")
    sec = manifest.get("secretPolicy", {})
    for key in ("containsSecrets", "privateKeysStored", "seedsOrMnemonicsStored", "passphrasesStored", "apiKeysOrCredentialsStored"):
        require(sec.get(key) is False, f"manifest secretPolicy.{key} must be false")
    require("discarded" in sec.get("proofSigningKey", "").lower() and "circleSigned=false" in sec.get("proofSigningKey", ""), "manifest proof key provenance note missing")

    listed = {entry["path"]: entry["sha256"] for entry in manifest.get("files", [])}
    actual_paths = {str(p.relative_to(BRIDGE)) for p in BRIDGE.rglob("*") if p.is_file() and p.name != "manifest.json"}
    require(set(listed) == actual_paths, f"manifest file list mismatch: missing={sorted(actual_paths - set(listed))} extra={sorted(set(listed) - actual_paths)}")
    for rel, expected_hash in listed.items():
        p = BRIDGE / rel
        if p.is_file():
            require(sha256_hex(p.read_bytes()) == expected_hash, f"file sha256 mismatch for {rel}")
    raw_files = sorted(p.name for p in (BRIDGE / "raw").glob("*") if p.is_file())
    for rf in raw_files:
        text = (BRIDGE / "raw" / rf).read_text()
        for marker in FORBIDDEN_TEXT_MARKERS:
            require(marker not in text, f"secret marker {marker!r} in raw/{rf}")

    # ---------- load fixture files / vectors ----------
    category_files: dict[str, list[Path]] = {}
    vectors_by_id: dict[str, dict] = {}
    vector_file: dict[str, str] = {}
    all_vectors: list[dict] = []
    valid_categories = {"profiles", "quotes", "iris", "messages", "proofs", "records"}
    for path in sorted(BRIDGE.rglob("*.json")):
        rel = str(path.relative_to(BRIDGE))
        if rel == "manifest.json" or rel.startswith("raw/"):
            continue
        doc = json.loads(path.read_text())
        require(doc.get("schemaVersion") == "bridge-fixture/v1", f"{rel}: schemaVersion mismatch")
        require(doc.get("fixtureSet") == "bridge", f"{rel}: fixtureSet mismatch")
        cat = doc.get("category")
        require(cat in valid_categories, f"{rel}: invalid category {cat!r}")
        vecs = doc.get("vectors")
        require(isinstance(vecs, list) and len(vecs) > 0, f"{rel}: vectors must be a non-empty list")
        if not isinstance(vecs, list):
            continue
        category_files.setdefault(cat, []).append(path)
        for vec in vecs:
            if not isinstance(vec, dict):
                errors.append(f"{rel}: vector must be object")
                continue
            vid = vec.get("id")
            label = vec.get("label")
            origin = vec.get("origin")
            value = vec.get("value")
            require(isinstance(vid, str) and vid, f"{rel}: vector missing id")
            if isinstance(vid, str):
                require(vid not in vectors_by_id, f"duplicate vector id {vid}")
                vectors_by_id[vid] = vec
                vector_file[vid] = rel
            require(label in ("real", "synthetic"), f"{vid}: label must be real or synthetic")
            require(isinstance(origin, dict), f"{vid}: origin must be object")
            require(isinstance(value, (dict, list)), f"{vid}: value must be object or list")
            if not isinstance(origin, dict):
                continue
            require(isinstance(origin.get("source"), str) and origin["source"].strip() != "", f"{vid}: origin.source required")
            require(origin.get("sha256") == sha256_hex(canon(value)), f"{vid}: origin.sha256 does not match canonical value hash")
            kind = origin.get("kind")
            if label == "real":
                require(kind in ("public-documentation", "public-mainnet-capture"), f"{vid}: real vector has invalid origin.kind")
                require(isinstance(origin.get("capturedAt"), str) and origin["capturedAt"], f"{vid}: real vector requires capturedAt")
                if kind == "public-mainnet-capture":
                    require("captureFile" in origin and "captureSha256" in origin, f"{vid}: capture vector requires captureFile/captureSha256")
            elif label == "synthetic":
                require(kind == "synthetic-generated", f"{vid}: synthetic vector must use synthetic-generated origin.kind")
                require("captureFile" not in origin and "captureSha256" not in origin, f"{vid}: synthetic vector must not claim capture file")
            if "captureFile" in origin:
                cf = origin["captureFile"]
                require(label == "real", f"{vid}: captureFile only allowed on real vectors")
                require(isinstance(cf, str) and cf.startswith("raw/"), f"{vid}: captureFile must be under raw/")
                cap = BRIDGE / cf
                require(cap.is_file(), f"{vid}: missing capture file {cf}")
                if cap.is_file():
                    require(origin.get("captureSha256") == sha256_hex(cap.read_bytes()), f"{vid}: captureSha256 mismatch for {cf}")
                require(cf in listed, f"{vid}: capture file {cf} not listed in manifest")
            scan_secrets(value, vid)
            all_vectors.append(vec)

    require(set(category_files) == valid_categories, f"missing fixture categories: {sorted(valid_categories - set(category_files))}")
    manifest_counts = manifest.get("counts", {})
    real_count = sum(1 for v in all_vectors if v.get("label") == "real")
    synth_count = sum(1 for v in all_vectors if v.get("label") == "synthetic")
    require(manifest_counts == {"total": len(all_vectors), "real": real_count, "synthetic": synth_count}, "manifest counts mismatch")
    require(len(all_vectors) >= 100, f"expected at least 100 vectors, got {len(all_vectors)}")
    require(real_count >= 5, f"expected real provenance vectors, got {real_count}")
    require(synth_count >= 80, f"expected synthetic vectors, got {synth_count}")

    required = manifest.get("requiredNegativeCaseKinds", {})

    # ---------- profiles ----------
    eth = vectors_by_id.get("profile.ethereum-mainnet", {}).get("value")
    arb = vectors_by_id.get("profile.arbitrum-one", {}).get("value")
    sol = vectors_by_id.get("profile.solana-mainnet-beta", {}).get("value")
    for name, prof in (("ethereum", eth), ("arbitrum", arb), ("solana", sol)):
        require(isinstance(prof, dict), f"missing {name} profile vector")
    if isinstance(eth, dict) and isinstance(arb, dict) and isinstance(sol, dict):
        expected_profiles = [
            ("profiles/ethereum-mainnet.json", "profile.ethereum-mainnet", eth),
            ("profiles/arbitrum-one.json", "profile.arbitrum-one", arb),
            ("profiles/solana-mainnet-beta.json", "profile.solana-mainnet-beta", sol),
        ]
        for rel, vid, _ in expected_profiles:
            vec = vectors_by_id.get(vid, {})
            require(vec.get("label") == "real", f"{vid}: profile must be labelled real")
            require(vec.get("origin", {}).get("kind") == "public-documentation", f"{vid}: profile must cite public documentation")
            require(vector_file.get(vid) == rel, f"{vid}: profile must live in {rel}")

        # EVM Ethereum profile
        require(eth.get("profileId") == "ethereum-mainnet" and eth.get("family") == "evm", "ethereum profile identity mismatch")
        require(eth.get("chainId") == 1 and eth.get("cctpDomain") == 0, "ethereum profile chainId/domain must be 1/0")
        require(eth.get("nativeUsdc", {}).get("address", "").lower() == ETH_USDC, "ethereum native USDC address mismatch")
        require(eth.get("nativeUsdc", {}).get("isNative") is True and eth.get("nativeUsdc", {}).get("decimals") == 6, "ethereum USDC native/decimals mismatch")
        ec = eth.get("contracts", {})
        require(ec.get("tokenMessengerV2", "").lower() == TM_V2, "ethereum TokenMessengerV2 mismatch")
        require(ec.get("tokenMessengerWithFeesV2", "").lower() == TM_FEES_V2, "ethereum TokenMessengerWithFees mismatch")
        require(ec.get("messageTransmitterV2", "").lower() == MT_V2, "ethereum MessageTransmitterV2 mismatch")
        require(ec.get("tokenMinterV2", "").lower() == MINTER_V2, "ethereum TokenMinterV2 mismatch")
        require(ec.get("messageV2", "").lower() == MSG_V2, "ethereum MessageV2 mismatch")
        require(eth.get("spenderAllowlist") == [eth.get("contracts", {}).get("tokenMessengerV2")], "ethereum spender allowlist must contain only TokenMessengerV2")
        require(eth.get("explorerBaseUrl") == "https://etherscan.io", "ethereum explorer mismatch")
        ep = eth.get("endpointPolicy", {})
        require(ep.get("flag") == "--ethereum-rpc-url" and ep.get("env") == "UNICLAVIGER_ETHEREUM_RPC_URL", "ethereum endpoint flag/env mismatch")
        for key in ("firstNonEmptyWins", "invalidFirstNonEmptyRejects"):
            require(ep.get(key) is True, f"ethereum endpointPolicy.{key} must be true")
        for key in ("configFileEndpointKeysAllowed", "solanaSettingsFallbackAllowed", "crossProfileFallbackAllowed"):
            require(ep.get(key) is False, f"ethereum endpointPolicy.{key} must be false")

        # EVM Arbitrum profile
        require(arb.get("profileId") == "arbitrum-one" and arb.get("family") == "evm", "arbitrum profile identity mismatch")
        require(arb.get("chainId") == 42161 and arb.get("cctpDomain") == 3, "arbitrum profile chainId/domain must be 42161/3")
        require(arb.get("nativeUsdc", {}).get("address", "").lower() == ARB_USDC, "arbitrum native USDC address mismatch")
        require(arb.get("nativeUsdc", {}).get("isNative") is True and arb.get("nativeUsdc", {}).get("decimals") == 6, "arbitrum USDC native/decimals mismatch")
        ac = arb.get("contracts", {})
        require(ac.get("tokenMessengerV2", "").lower() == TM_V2, "arbitrum TokenMessengerV2 mismatch")
        require(ac.get("tokenMessengerWithFeesV2", "").lower() == TM_FEES_V2, "arbitrum TokenMessengerWithFees mismatch")
        require(ac.get("messageTransmitterV2", "").lower() == MT_V2, "arbitrum MessageTransmitterV2 mismatch")
        require(ac.get("tokenMinterV2", "").lower() == MINTER_V2, "arbitrum TokenMinterV2 mismatch")
        require(ac.get("messageV2", "").lower() == MSG_V2, "arbitrum MessageV2 mismatch")
        require(arb.get("spenderAllowlist") == [arb.get("contracts", {}).get("tokenMessengerV2")], "arbitrum spender allowlist must contain only TokenMessengerV2")
        require(arb.get("explorerBaseUrl") == "https://arbiscan.io", "arbitrum explorer mismatch")
        aep = arb.get("endpointPolicy", {})
        require(aep.get("flag") == "--arbitrum-rpc-url" and aep.get("env") == "UNICLAVIGER_ARBITRUM_RPC_URL", "arbitrum endpoint flag/env mismatch")
        for key in ("firstNonEmptyWins", "invalidFirstNonEmptyRejects"):
            require(aep.get(key) is True, f"arbitrum endpointPolicy.{key} must be true")
        for key in ("configFileEndpointKeysAllowed", "solanaSettingsFallbackAllowed", "crossProfileFallbackAllowed"):
            require(aep.get(key) is False, f"arbitrum endpointPolicy.{key} must be false")

        # explicit EVM non-interchangeability
        eth_identity = (eth.get("profileId"), eth.get("chainId"), eth.get("cctpDomain"),
                        eth.get("nativeUsdc", {}).get("address", "").lower(),
                        eth.get("publicRpcDefault"), eth.get("explorerBaseUrl"),
                        ep.get("flag"), ep.get("env"))
        arb_identity = (arb.get("profileId"), arb.get("chainId"), arb.get("cctpDomain"),
                        arb.get("nativeUsdc", {}).get("address", "").lower(),
                        arb.get("publicRpcDefault"), arb.get("explorerBaseUrl"),
                        aep.get("flag"), aep.get("env"))
        for idx, name in enumerate(("profileId", "chainId", "cctpDomain", "nativeUsdc", "publicRpcDefault", "explorer", "flag", "env")):
            require(eth_identity[idx] != arb_identity[idx], f"EVM profiles must differ in {name}")
        require(isinstance(eth.get("publicRpcDefault"), str) and eth["publicRpcDefault"].startswith("https://"), "ethereum publicRpcDefault invalid")
        require(isinstance(arb.get("publicRpcDefault"), str) and arb["publicRpcDefault"].startswith("https://"), "arbitrum publicRpcDefault invalid")
        require(eth.get("publicRpcDefault") != arb.get("publicRpcDefault"), "EVM public RPC defaults must differ")
        require(eth.get("chainId") not in (arb.get("chainId"), 42161) and arb.get("cctpDomain") not in (0, 5), "profile domain/chainId cross-contamination")
        require(eth.get("finality", {}).get("fastThreshold") == 1000 and eth.get("finality", {}).get("standardThreshold") == 2000, "ethereum finality thresholds mismatch")
        require(arb.get("finality", {}).get("fastThreshold") == 1000 and arb.get("finality", {}).get("standardThreshold") == 2000, "arbitrum finality thresholds mismatch")

        # Solana profile
        require(sol.get("profileId") == "solana-mainnet-beta" and sol.get("family") == "solana", "solana profile identity mismatch")
        require(sol.get("cluster") == "mainnet-beta" and sol.get("cctpDomain") == 5, "solana profile cluster/domain must be mainnet-beta/5")
        require(sol.get("genesisHash") == "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "solana genesisHash mismatch")
        require(sol.get("nativeUsdc", {}).get("mint") == SOL_USDC_MINT, "solana native USDC mint mismatch")
        require(sol.get("nativeUsdc", {}).get("isNative") is True and sol.get("nativeUsdc", {}).get("decimals") == 6, "solana USDC native/decimals mismatch")
        sp = sol.get("programs", {})
        require(sp.get("tokenMessengerMinterV2") == SOL_TM, "solana TokenMessengerMinterV2 program mismatch")
        require(sp.get("messageTransmitterV2") == SOL_MT, "solana MessageTransmitterV2 program mismatch")
        require(sol.get("tokenProgram") == TOKEN_PROGRAM and sol.get("associatedTokenProgram") == ATA_PROGRAM, "solana token/ATA program mismatch")
        sep = sol.get("endpointPolicy", {})
        require(sep.get("flag") == "--rpc-url" and sep.get("env") == "UNICLAVIGER_RPC_URL", "solana endpoint flag/env mismatch")
        require(sep.get("participatesInEvmResolution") is False, "solana endpoint policy must not participate in EVM resolution")
        require(sol.get("finality", {}).get("fastThreshold") == 1000 and sol.get("finality", {}).get("standardThreshold") == 2000, "solana finality thresholds mismatch")
        for addr, label in ((SOL_USDC_MINT, "solana usdc mint"), (SOL_TM, "solana TM"), (SOL_MT, "solana MT"), (TOKEN_PROGRAM, "token program"), (ATA_PROGRAM, "ATA program")):
            require(is_sol_pubkey(addr), f"{label} must be a 32-byte base58 public key")
        require(ETH_USDC != ARB_USDC and ETH_USDC != SOL_USDC_MINT.lower() and ARB_USDC != SOL_USDC_MINT.lower(), "native USDC identities must differ across profiles")

        # Solana mint/ATA samples
        mint_vec = vectors_by_id.get("sample.solana-mainnet-beta.usdc-mint", {})
        mint_val = mint_vec.get("value", {})
        require(mint_vec.get("label") == "synthetic", "Solana USDC mint sample must be synthetic")
        require(mint_val.get("accountAddress") == SOL_USDC_MINT and mint_val.get("ownerProgram") == TOKEN_PROGRAM, "Solana mint sample address/owner mismatch")
        require(mint_val.get("dataLength") == 82 and mint_val.get("isNativeUsdcMint") is True, "Solana mint sample layout/flag mismatch")
        try:
            mint_data = base64.b64decode(mint_val.get("dataBase64", ""), validate=True)
            require(len(mint_data) == 82 and mint_data[44] == 6 and mint_data[45] == 1, "Solana mint sample base64 layout mismatch")
        except Exception as exc:
            errors.append(f"Solana mint sample base64 invalid: {exc}")

        ata_valid_vec = vectors_by_id.get("sample.solana-mainnet-beta.ata-valid", {})
        av = ata_valid_vec.get("value", {})
        require(ata_valid_vec.get("label") == "synthetic", "Solana ATA sample must be synthetic")
        require(av.get("accountAddress") == derive_ata(av.get("owner", ""), av.get("mint", "")), "Solana valid ATA address derivation mismatch")
        require(av.get("expected", {}).get("disposition") == "accept", "Solana valid ATA sample must be accept")
        require(av.get("decoded", {}).get("mint") == SOL_USDC_MINT and av.get("decoded", {}).get("owner") == av.get("owner"), "Solana valid ATA decoded fields mismatch")
        try:
            token_data = base64.b64decode(av.get("dataBase64", ""), validate=True)
            require(len(token_data) == 165 and token_data[:32] == b58decode(SOL_USDC_MINT) and token_data[32:64] == b58decode(av.get("owner", "")), "Solana valid ATA raw token account layout mismatch")
        except Exception as exc:
            errors.append(f"Solana valid ATA base64 invalid: {exc}")
        for vid, reason in (
            ("sample.solana-mainnet-beta.usdc-mint-fake", "NonNativeUsdc"),
            ("sample.solana-mainnet-beta.ata-missing", "AtaMissing"),
            ("sample.solana-mainnet-beta.ata-wrong-mint", "WrongMint"),
            ("sample.solana-mainnet-beta.ata-wrong-owner", "WrongOwner"),
            ("sample.solana-mainnet-beta.ata-wrong-derivation", "AddressMismatch"),
        ):
            v = vectors_by_id.get(vid, {}).get("value", {})
            require(v.get("expected", {}).get("reasonCode") == reason, f"{vid}: expected reject reason {reason}")
        missing = vectors_by_id.get("sample.solana-mainnet-beta.ata-missing", {}).get("value", {})
        require(missing.get("accountExists") is False, "ATA missing sample must have accountExists false")
        wrong_owner = vectors_by_id.get("sample.solana-mainnet-beta.ata-wrong-owner", {}).get("value", {})
        require(wrong_owner.get("decoded", {}).get("owner") != wrong_owner.get("owner"), "ATA wrong-owner sample must have mismatched owner")
        wrong_mint = vectors_by_id.get("sample.solana-mainnet-beta.ata-wrong-mint", {}).get("value", {})
        require(wrong_mint.get("decoded", {}).get("mint") != SOL_USDC_MINT, "ATA wrong-mint sample must have mismatched mint")
        wrong_der = vectors_by_id.get("sample.solana-mainnet-beta.ata-wrong-derivation", {}).get("value", {})
        require(wrong_der.get("accountAddress") != derive_ata(wrong_der.get("owner", ""), wrong_der.get("mint", "")), "ATA wrong-derivation sample must not equal derived ATA")

    # ---------- bindings ----------
    routes: dict[str, dict] = {}
    binding_reasons: set[str] = set()
    for vec in [v for v in all_vectors if vector_file.get(v["id"]) == "profiles/bindings.json"]:
        val = vec.get("value", {})
        exp = val.get("expected", {})
        if exp.get("disposition") == "accept":
            rid = val.get("routeId")
            require(rid not in routes, f"duplicate route {rid}")
            require(val.get("allowed") is True and val.get("asset") == "USDC" and val.get("nativeAssetOnly") is True, f"{rid}: route binding asset/allowed mismatch")
            src_prof = vectors_by_id.get(f"profile.{val.get('sourceProfileId')}", {}).get("value")
            dst_prof = vectors_by_id.get(f"profile.{val.get('destinationProfileId')}", {}).get("value")
            require(isinstance(src_prof, dict) and isinstance(dst_prof, dict), f"{rid}: route references unknown profile")
            if isinstance(src_prof, dict) and isinstance(dst_prof, dict):
                require(val.get("sourceDomain") == src_prof.get("cctpDomain") and val.get("destinationDomain") == dst_prof.get("cctpDomain"), f"{rid}: route domains do not match profiles")
            routes[rid] = val
        else:
            reason = exp.get("reasonCode")
            require(isinstance(reason, str) and reason, f"{vec['id']}: negative binding requires reasonCode")
            binding_reasons.add(reason)
    require(len(routes) == 4, f"expected exactly 4 allowed routes, got {len(routes)}")
    expected_route_ids = {
        "ethereum-mainnet->solana-mainnet-beta",
        "solana-mainnet-beta->ethereum-mainnet",
        "arbitrum-one->solana-mainnet-beta",
        "solana-mainnet-beta->arbitrum-one",
    }
    require(set(routes) == expected_route_ids, f"allowed route set mismatch: {sorted(routes)}")
    for reason in required.get("bindings", {}).get("rejectReasons", []):
        require(reason in binding_reasons, f"missing required negative binding reason {reason}")
    for vid, field, expected_val, actual_val in (
        ("binding.reject.ethereum-profile-with-arbitrum-domain", "cctpDomain", 0, 3),
        ("binding.reject.arbitrum-profile-with-ethereum-domain", "cctpDomain", 3, 0),
        ("binding.reject.ethereum-profile-with-arbitrum-chain-id", "chainId", 1, 42161),
        ("binding.reject.arbitrum-profile-with-ethereum-chain-id", "chainId", 42161, 1),
    ):
        mut = vectors_by_id.get(vid, {}).get("value", {}).get("mutation", {})
        require(mut == {"field": field, "expected": expected_val, "actual": actual_val}, f"{vid}: cross-wire mutation mismatch")

    # ---------- real fee-source captures ----------
    fee_schedules: dict[str, dict[int, Decimal]] = {}
    real_capture_ids = []
    for vec in [v for v in all_vectors if v.get("label") == "real" and vector_file.get(v["id"]) == "quotes/fee-sources.json"]:
        vid = vec["id"]
        val = vec.get("value", {})
        origin = vec.get("origin", {})
        require(origin.get("kind") == "public-mainnet-capture", f"{vid}: fee source must be a public mainnet capture")
        cf = origin.get("captureFile")
        require(isinstance(cf, str) and cf.startswith("raw/"), f"{vid}: missing raw capture file")
        if not isinstance(cf, str):
            continue
        raw_text = (BRIDGE / cf).read_text()
        require(val.get("responseText") == raw_text, f"{vid}: responseText does not match raw capture bytes")
        raw_json = json.loads(raw_text, parse_float=Decimal)
        real_capture_ids.append(vid)
        if "feeSchedule" in val:
            require(isinstance(raw_json, list), f"{vid}: raw fee capture must be an array")
            parsed = {int(e["finalityThreshold"]): str(e["minimumFee"]) for e in raw_json}
            local = {int(e["finalityThreshold"]): str(e["minimumFeeBps"]) for e in val["feeSchedule"]}
            require(parsed == local, f"{vid}: feeSchedule does not match captured response")
            fee_schedules[val.get("routeId")] = {k: Decimal(v) for k, v in local.items()}
            require(val.get("sourceDomain") == routes.get(val.get("routeId"), {}).get("sourceDomain"), f"{vid}: fee source domain mismatch")
            require(val.get("destinationDomain") == routes.get(val.get("routeId"), {}).get("destinationDomain"), f"{vid}: fee destination domain mismatch")
        elif "allowanceUsdcDecimal" in val:
            require(str(raw_json.get("allowance")) == val.get("allowanceUsdcDecimal"), f"{vid}: allowance decimal mismatch")
            require(raw_json.get("lastUpdated") == val.get("lastUpdated"), f"{vid}: allowance timestamp mismatch")
            require(val.get("unit") == "USDC" and val.get("decimals") == 6, f"{vid}: allowance unit/decimals mismatch")
    require(len(real_capture_ids) == 5, f"expected 5 real Iris capture vectors, got {len(real_capture_ids)}")
    require(set(fee_schedules) == expected_route_ids, f"real fee schedule route coverage mismatch: {sorted(fee_schedules)}")

    # ---------- quotes ----------
    quote_vectors = [v for v in all_vectors if vector_file.get(v["id"]) == "quotes/cctp-quotes.json"]
    quote_accept_pairs = set()
    quote_reasons: set[str] = set()
    max_amount = Decimal("10000000000000")  # 10,000,000 USDC in 6-dec units
    for vec in quote_vectors:
        vid = vec["id"]
        val = vec.get("value", {})
        exp = val.get("expected", {})
        case_kind = val.get("caseKind")
        if case_kind == "standard_fallback":
            require(val.get("requestedMode") == "fast" and val.get("actualMode") == "standard", f"{vid}: fallback modes mismatch")
            require(val.get("requestedFinalityThreshold") == 1000 and val.get("actualFinalityThresholdExecuted") == 2000, f"{vid}: fallback thresholds mismatch")
            require(val.get("reBurnAllowed") is False and val.get("extraFeeCharged") is False and val.get("mustReportBothModes") is True, f"{vid}: fallback flags mismatch")
            require(val.get("protocolFeeBaseUnits") == "0" and val.get("feeExecutedBaseUnits") == "0", f"{vid}: fallback fee must be zero")
            require(exp.get("disposition") == "report_mode_mismatch" and exp.get("reasonCode") == "RequestedFastActualStandard", f"{vid}: fallback expected block mismatch")
            continue
        rid = val.get("routeId")
        require(rid in routes, f"{vid}: unknown route {rid}")
        if rid not in routes:
            continue
        route = routes[rid]
        require(val.get("sourceDomain") == route["sourceDomain"] and val.get("destinationDomain") == route["destinationDomain"], f"{vid}: quote domains mismatch route")
        require(val.get("sourceProfileId") == route["sourceProfileId"] and val.get("destinationProfileId") == route["destinationProfileId"], f"{vid}: quote profiles mismatch route")
        require(val.get("asset") == "USDC" and val.get("amountDecimals") == 6 and val.get("unit") == "USDC", f"{vid}: quote asset/decimals/unit mismatch")
        require(isinstance(val.get("quotedAt"), str) and val["quotedAt"], f"{vid}: quotedAt missing")
        mode = val.get("requestedMode")
        require(mode in ("standard", "fast") and val.get("mode") == mode, f"{vid}: quote mode mismatch")
        if exp.get("disposition") == "accept":
            quote_accept_pairs.add((rid, mode))
            require(case_kind == "accept", f"{vid}: accepted quote must have caseKind accept")
            require(exp.get("reasonCode") is None, f"{vid}: accepted quote must have null reasonCode")
            amount_s = val.get("amountBaseUnits")
            require(isinstance(amount_s, str) and amount_s.isdigit(), f"{vid}: accepted amountBaseUnits must be canonical integer string")
            if isinstance(amount_s, str) and amount_s.isdigit():
                amount = int(amount_s)
                require(1 <= amount <= int(max_amount), f"{vid}: accepted amount out of range")
                bps = Decimal(val.get("feeBps"))
                expected_fee = int((Decimal(amount) * bps / Decimal(10000)).to_integral_value(rounding="ROUND_FLOOR"))
                require(val.get("protocolFeeBaseUnits") == str(expected_fee), f"{vid}: protocol fee arithmetic mismatch")
                require(val.get("maxFeeBaseUnits") == str(expected_fee), f"{vid}: max fee must equal quoted fee with no buffer")
                require(val.get("minReceivedBaseUnits") == str(amount - expected_fee), f"{vid}: minReceived arithmetic mismatch")
                require(val.get("netReceivedBaseUnits") == str(amount - expected_fee), f"{vid}: netReceived arithmetic mismatch")
                require(amount - expected_fee > 0, f"{vid}: accepted quote net must be positive")
                require(val.get("feeBoundConfirmation") == {"equalsQuotedFee": True, "bufferBaseUnits": "0"}, f"{vid}: feeBoundConfirmation mismatch")
            threshold = 2000 if mode == "standard" else 1000
            require(val.get("minFinalityThreshold") == threshold and val.get("expectedFinalityThresholdExecuted") == threshold, f"{vid}: quote finality threshold mismatch")
            fs = val.get("feeSchedule", {})
            require(fs.get("available") is True, f"{vid}: accepted quote feeSchedule must be available")
            if mode == "standard":
                require(Decimal(val.get("feeBps")) == 0 and val.get("protocolFeeBaseUnits") == "0", f"{vid}: Standard protocol fee must be zero")
            else:
                src_vid = fs.get("sourceVectorId")
                require(src_vid in real_capture_ids, f"{vid}: Fast quote must reference a real fee-source vector")
                sched = fee_schedules.get(rid, {})
                require(Decimal(val.get("feeBps")) == sched.get(1000, Decimal(-1)), f"{vid}: Fast feeBps does not match frozen real fee schedule")
        else:
            require(case_kind != "accept", f"{vid}: rejected quote must not have accept caseKind")
            reason = exp.get("reasonCode")
            require(isinstance(reason, str) and reason, f"{vid}: rejected quote requires reasonCode")
            quote_reasons.add(reason)
            if reason == "AmountZero":
                require(val.get("amountBaseUnits") == "0", f"{vid}: zero amount sample mismatch")
            elif reason == "AmountNegative":
                require(str(val.get("amountBaseUnits")).startswith("-"), f"{vid}: negative amount sample mismatch")
            elif reason == "AmountOverPrecision":
                frac = str(val.get("amountBaseUnits")).split(".")[1]
                require(len(frac) > 6, f"{vid}: overprecision sample does not have >6 decimals")
            elif reason == "AmountAboveLimit":
                require(Decimal(val.get("amountBaseUnits")) > max_amount, f"{vid}: above-limit sample not above limit")
            elif reason == "NetNotPositive":
                require(int(val.get("netReceivedBaseUnits", "1")) <= 0, f"{vid}: net-not-positive sample mismatch")
            elif reason == "FeeBoundBelowQuotedFee":
                require(int(val.get("maxFeeBaseUnits")) < int(val.get("protocolFeeBaseUnits")), f"{vid}: fee-bound-below-quote sample mismatch")
            elif reason == "FastAllowanceInsufficient":
                fa = val.get("fastAllowance", {})
                require(int(fa.get("allowanceBaseUnits", "0")) < int(fa.get("requiredBaseUnits", "0")), f"{vid}: allowance sample mismatch")
                require("use_standard" in val.get("alternatives", []), f"{vid}: allowance reject must offer standard alternative")
            elif reason == "ProtocolFeeUnknown":
                for field in ("feeBps", "protocolFeeBaseUnits", "maxFeeBaseUnits", "minReceivedBaseUnits", "netReceivedBaseUnits"):
                    require(val.get(field) is None, f"{vid}: unknown fee field {field} must be null, not zero")
                require(len(val.get("missingReasons", [])) > 0, f"{vid}: unknown fee requires missingReasons")
    for rid in expected_route_ids:
        for mode in ("standard", "fast"):
            require((rid, mode) in quote_accept_pairs, f"missing accepted quote for {rid} {mode}")
    for reason in required.get("quotes", {}).get("rejectReasons", []):
        require(reason in quote_reasons, f"missing required quote reject reason {reason}")
    require(required.get("quotes", {}).get("postSubmitCaseKind") in {v.get("value", {}).get("caseKind") for v in quote_vectors}, "missing post-submit standard fallback quote vector")
    require(any(v.get("value", {}).get("caseKind") == "accept" and Decimal(str(v.get("value", {}).get("amountBaseUnits", "0"))) == max_amount for v in quote_vectors), "missing accepted max-amount boundary quote")
    require(any(v.get("value", {}).get("expected", {}).get("reasonCode") == "AmountAboveLimit" for v in quote_vectors), "missing amount-above-limit quote reject")

    # ---------- messages ----------
    message_vectors = [v for v in all_vectors if vector_file.get(v["id"]) == "messages/burn-messages.json"]
    message_by_id: dict[str, dict] = {}
    message_case_kinds: set[str] = set()
    for vec in message_vectors:
        vid = vec["id"]
        val = vec.get("value", {})
        message_by_id[vid] = val
        header = val.get("header", {})
        body = val.get("body", {})
        exp = val.get("expected", {})
        case_kind = val.get("caseKind")
        message_case_kinds.add(case_kind)
        try:
            raw = hexbytes(val.get("rawHex", ""))
        except Exception as exc:
            errors.append(f"{vid}: invalid rawHex: {exc}")
            continue
        require(len(raw) >= 148 + 228, f"{vid}: raw message too short ({len(raw)} bytes)")
        if len(raw) < 148 + 228:
            continue
        # reconstruct raw from structured fields and compare
        try:
            rebuilt = bytearray()
            rebuilt += int(header["version"]).to_bytes(4, "big")
            rebuilt += int(header["sourceDomain"]).to_bytes(4, "big")
            rebuilt += int(header["destinationDomain"]).to_bytes(4, "big")
            rebuilt += hexbytes(header["nonce"])
            rebuilt += hexbytes(header["sender"])
            rebuilt += hexbytes(header["recipient"])
            rebuilt += hexbytes(header["destinationCaller"])
            rebuilt += int(header["minFinalityThreshold"]).to_bytes(4, "big")
            rebuilt += int(header["finalityThresholdExecuted"]).to_bytes(4, "big")
            rebuilt += int(body["version"]).to_bytes(4, "big")
            rebuilt += hexbytes(body["burnToken"])
            rebuilt += hexbytes(body["mintRecipient"])
            rebuilt += int(body["amountBaseUnits"]).to_bytes(32, "big")
            rebuilt += hexbytes(body["messageSender"])
            rebuilt += int(body["maxFeeBaseUnits"]).to_bytes(32, "big")
            rebuilt += int(body["feeExecutedBaseUnits"]).to_bytes(32, "big")
            rebuilt += int(body["expirationBlock"]).to_bytes(32, "big")
            rebuilt += hexbytes(body["hookDataHex"])
            require(bytes(rebuilt) == raw, f"{vid}: structured header/body does not rebuild rawHex")
        except Exception as exc:
            errors.append(f"{vid}: structured message field invalid: {exc}")
            continue
        # offset-level checks against raw bytes
        require(u32(raw, 0) == header["version"], f"{vid}: header version offset mismatch")
        require(u32(raw, 4) == header["sourceDomain"], f"{vid}: sourceDomain offset mismatch")
        require(u32(raw, 8) == header["destinationDomain"], f"{vid}: destinationDomain offset mismatch")
        require(raw[12:44] == hexbytes(header["nonce"]), f"{vid}: nonce offset mismatch")
        require(raw[44:76] == hexbytes(header["sender"]), f"{vid}: sender offset mismatch")
        require(raw[76:108] == hexbytes(header["recipient"]), f"{vid}: recipient offset mismatch")
        require(raw[108:140] == hexbytes(header["destinationCaller"]), f"{vid}: destinationCaller offset mismatch")
        require(u32(raw, 140) == header["minFinalityThreshold"], f"{vid}: minFinalityThreshold offset mismatch")
        require(u32(raw, 144) == header["finalityThresholdExecuted"], f"{vid}: finalityThresholdExecuted offset mismatch")
        require(u32(raw, 148) == body["version"], f"{vid}: body version offset mismatch")
        require(raw[152:184] == hexbytes(body["burnToken"]), f"{vid}: burnToken offset mismatch")
        require(raw[184:216] == hexbytes(body["mintRecipient"]), f"{vid}: mintRecipient offset mismatch")
        require(u256(raw, 216) == int(body["amountBaseUnits"]), f"{vid}: amount offset mismatch")
        require(raw[248:280] == hexbytes(body["messageSender"]), f"{vid}: messageSender offset mismatch")
        require(u256(raw, 280) == int(body["maxFeeBaseUnits"]), f"{vid}: maxFee offset mismatch")
        require(u256(raw, 312) == int(body["feeExecutedBaseUnits"]), f"{vid}: feeExecuted offset mismatch")
        require(u256(raw, 344) == int(body["expirationBlock"]), f"{vid}: expirationBlock offset mismatch")
        require(raw[376:] == hexbytes(body["hookDataHex"]), f"{vid}: hookData offset mismatch")
        require("0x" + keccak256(raw).hex() == val.get("messageHashKeccak256"), f"{vid}: keccak256 message hash mismatch")

        bound_route = exp.get("boundRouteId")
        require(bound_route in routes, f"{vid}: boundRouteId missing/unknown")
        req_fields = ("boundSourceDomain", "boundDestinationDomain", "boundAssetAddress", "boundRecipient",
                      "boundAmountBaseUnits", "boundPayer", "boundHeaderSenderHex", "boundMode",
                      "boundFeeBoundBaseUnits", "boundFeeExecutedBaseUnits", "expirationBlock")
        for f in req_fields:
            require(f in exp, f"{vid}: expected.{f} missing")
        if any(f not in exp for f in req_fields):
            continue
        try:
            bound_asset = bytes32_for_address(exp["boundAssetAddress"])
            bound_recipient = bytes32_for_address(exp["boundRecipient"])
            bound_sender = hexbytes(exp["boundHeaderSenderHex"])
            bound_payer = bytes32_for_address(exp["boundPayer"])
        except Exception as exc:
            errors.append(f"{vid}: invalid bound address/hex: {exc}")
            continue
        header_sender = hexbytes(header["sender"])
        recipient = hexbytes(body["mintRecipient"])
        burn_token = hexbytes(body["burnToken"])
        message_sender = hexbytes(body["messageSender"])
        amount = int(body["amountBaseUnits"])
        max_fee = int(body["maxFeeBaseUnits"])
        fee_exec = int(body["feeExecutedBaseUnits"])
        hook = hexbytes(body["hookDataHex"])

        if case_kind == "valid":
            require(exp.get("disposition") == "accept" and exp.get("reasonCode") is None, f"{vid}: valid message must accept with null reasonCode")
            require(header["sourceDomain"] == exp["boundSourceDomain"] and header["destinationDomain"] == exp["boundDestinationDomain"], f"{vid}: valid domain mismatch")
            require(header_sender == bound_sender, f"{vid}: valid header sender mismatch")
            require(burn_token == bound_asset, f"{vid}: valid burnToken mismatch")
            require(recipient == bound_recipient, f"{vid}: valid mintRecipient mismatch")
            require(amount == int(exp["boundAmountBaseUnits"]), f"{vid}: valid amount mismatch")
            require(message_sender == bound_payer, f"{vid}: valid messageSender mismatch")
            require(str(max_fee) == exp["boundFeeBoundBaseUnits"] and str(fee_exec) == exp["boundFeeExecutedBaseUnits"], f"{vid}: valid fee fields mismatch")
            require(fee_exec <= max_fee and amount > fee_exec, f"{vid}: valid fee bounds must satisfy 0 <= fee <= maxFee < amount")
            require(hook == b"", f"{vid}: valid USDC transfer must have empty hookData")
            require(header["version"] == 1 and body["version"] == 1, f"{vid}: valid message version must be 1")
            mode = exp["boundMode"]
            require(mode in ("standard", "fast"), f"{vid}: boundMode invalid")
            threshold = 1000 if mode == "fast" else 2000
            require(header["minFinalityThreshold"] == threshold and header["finalityThresholdExecuted"] == threshold, f"{vid}: valid finality threshold mismatch")
            require(str(body["expirationBlock"]) == exp["expirationBlock"], f"{vid}: valid expirationBlock mismatch")
            # header sender/recipient must equal the frozen source/destination messenger address
            src_prof = vectors_by_id.get(f"profile.{val.get('routeId', '').split('->')[0]}", {}).get("value", {})
            dst_prof = vectors_by_id.get(f"profile.{val.get('routeId', '').split('->')[-1]}", {}).get("value", {})
            src_messenger = src_prof.get("contracts", {}).get("tokenMessengerV2") or src_prof.get("programs", {}).get("tokenMessengerMinterV2")
            dst_messenger = dst_prof.get("contracts", {}).get("tokenMessengerV2") or dst_prof.get("programs", {}).get("tokenMessengerMinterV2")
            if src_messenger:
                require(header_sender == bytes32_for_address(src_messenger), f"{vid}: header sender is not source TokenMessenger")
            if dst_messenger:
                require(hexbytes(header["recipient"]) == bytes32_for_address(dst_messenger), f"{vid}: header recipient is not destination TokenMessenger")
        else:
            require(exp.get("disposition") == "reject" and isinstance(exp.get("reasonCode"), str) and exp["reasonCode"], f"{vid}: malicious message must reject with reasonCode")
            if case_kind == "wrong_source_domain":
                require(header["sourceDomain"] != exp["boundSourceDomain"], f"{vid}: wrong_source_domain not violated")
            elif case_kind == "wrong_destination_domain":
                require(header["destinationDomain"] != exp["boundDestinationDomain"], f"{vid}: wrong_destination_domain not violated")
            elif case_kind in ("wrong_asset_usdc_e", "wrong_asset_fake_usdc"):
                require(burn_token != bound_asset, f"{vid}: wrong asset message did not change asset")
                if case_kind == "wrong_asset_usdc_e":
                    require(burn_token == evm_addr32(USDC_E_ARB), f"{vid}: USDC.e wrong-asset sample mismatch")
            elif case_kind == "wrong_recipient":
                require(recipient != bound_recipient, f"{vid}: wrong recipient not violated")
            elif case_kind == "amount_mismatch":
                require(amount != int(exp["boundAmountBaseUnits"]), f"{vid}: amount mismatch not violated")
            elif case_kind == "fee_exceeds_max_fee":
                require(fee_exec > max_fee, f"{vid}: fee_exceeds_max_fee not violated")
            elif case_kind == "net_not_positive":
                require(amount <= fee_exec, f"{vid}: net_not_positive not violated")
            elif case_kind == "hook_data_not_empty":
                require(len(hook) > 0, f"{vid}: hook_data_not_empty not violated")
            elif case_kind == "wrong_version":
                require(header["version"] != 1, f"{vid}: wrong_version not violated")
            elif case_kind == "sender_mismatch":
                require(header_sender != bound_sender, f"{vid}: sender_mismatch not violated")
    for kind in required.get("messages", {}).get("caseKinds", []):
        require(kind in message_case_kinds, f"missing required malicious message caseKind {kind}")
    require(sum(1 for v in message_vectors if v.get("value", {}).get("caseKind") == "valid") >= 8, "expected valid messages for all four routes x standard/fast")

    # ---------- proofs ----------
    proof_vectors = [v for v in all_vectors if vector_file.get(v["id"]) == "proofs/proofs.json"]
    proof_by_id: dict[str, dict] = {}
    proof_case_kinds: set[str] = set()
    seen_test_pubkey = None
    for vec in proof_vectors:
        vid = vec["id"]
        val = vec.get("value", {})
        proof_by_id[vid] = val
        case_kind = val.get("caseKind")
        proof_case_kinds.add(case_kind)
        att = val.get("attestation", {})
        binding = val.get("binding", {})
        dest = val.get("destinationEvidence", {})
        exp = val.get("expected", {})
        claimed_id = val.get("messageVectorId")
        signed_id = val.get("signedMessageVectorId")
        require(claimed_id in message_by_id, f"{vid}: claimed messageVectorId missing")
        require(signed_id in message_by_id, f"{vid}: signedMessageVectorId missing")
        if claimed_id not in message_by_id or signed_id not in message_by_id:
            continue
        claimed_msg = message_by_id[claimed_id]
        signed_msg = message_by_id[signed_id]
        require(val.get("claimedMessageHashKeccak256") == claimed_msg.get("messageHashKeccak256"), f"{vid}: claimedMessageHash mismatch")
        pub_parsed = parse_pubkey(att.get("signerPublicKey"))
        require(pub_parsed is not None, f"{vid}: invalid test signerPublicKey")
        if pub_parsed is None:
            continue
        pub_point, pub_raw = pub_parsed
        addr = "0x" + keccak256(pub_raw[1:])[-20:].hex()
        require(att.get("signerAddress", "").lower() == addr.lower(), f"{vid}: signerAddress does not match public key")
        if seen_test_pubkey is None:
            seen_test_pubkey = att.get("signerPublicKey")
        else:
            require(att.get("signerPublicKey") == seen_test_pubkey, f"{vid}: test signer public key changed across proofs")
        require(att.get("circleSigned") is False, f"{vid}: synthetic proof must set circleSigned=false")
        require(att.get("status") == "complete", f"{vid}: attestation status must be complete")
        att_hex = att.get("attestationHex", "")
        try:
            sig = hexbytes(att_hex)
        except Exception as exc:
            errors.append(f"{vid}: invalid attestationHex: {exc}")
            continue
        require(att.get("attestationLengthBytes") == len(sig), f"{vid}: attestationLengthBytes mismatch")

        claimed_hash = hexbytes(claimed_msg["messageHashKeccak256"])
        signed_hash = hexbytes(signed_msg["messageHashKeccak256"])

        if case_kind == "invalid_attestation_length":
            require(len(sig) != 65 or len(sig) % 65 != 0, f"{vid}: invalid length sample actually has 65-byte length")
            require(att.get("validUnderTestKey") is False, f"{vid}: invalid length sample must set validUnderTestKey=false")
            require(exp.get("reasonCode") == "InvalidAttestationLength", f"{vid}: invalid length expected reason mismatch")
            require(exp.get("maySubmitReceive") is False, f"{vid}: invalid length maySubmitReceive must be false")
            require(not ecdsa_verify(pub_point, claimed_hash, sig), f"{vid}: malformed signature unexpectedly verified")
        else:
            require(len(sig) == 65, f"{vid}: expected 65-byte attestation signature, got {len(sig)}")
            require(att.get("validUnderTestKey") is True, f"{vid}: valid-signature sample must set validUnderTestKey=true")
            require(ecdsa_verify(pub_point, signed_hash, sig), f"{vid}: attestation does not verify under included test public key for signed message")
            if signed_id != claimed_id:
                require(not ecdsa_verify(pub_point, claimed_hash, sig), f"{vid}: substituted proof unexpectedly verifies for claimed message")
            else:
                require(ecdsa_verify(pub_point, claimed_hash, sig), f"{vid}: attestation does not verify for claimed message")

        # binding route identity
        brid = binding.get("routeId")
        require(brid in routes, f"{vid}: binding.routeId unknown")
        require(binding.get("expectedAsset") == "USDC", f"{vid}: binding expectedAsset must be USDC")

        if case_kind == "valid":
            require(exp.get("disposition") == "accept" and exp.get("reasonCode") is None, f"{vid}: valid proof must accept with null reasonCode")
            require(exp.get("maySubmitReceive") is True and exp.get("reattestAllowed") is False, f"{vid}: valid proof expected flags mismatch")
            require(att.get("expired") is False and att.get("fastExpired") is False, f"{vid}: valid proof must not be expired")
            require(att.get("observedBlock") and int(att["observedBlock"]) < int(att["expirationBlock"]), f"{vid}: valid proof observedBlock must precede expirationBlock")
            require(dest.get("consumed") is False and dest.get("creditEvidence") is None, f"{vid}: valid proof destination evidence must be unconsumed")
            require(brid == claimed_msg["routeId"], f"{vid}: binding route must match claimed message route")
            require(binding.get("expectedSourceDomain") == claimed_msg["header"]["sourceDomain"] and binding.get("expectedDestinationDomain") == claimed_msg["header"]["destinationDomain"], f"{vid}: binding domains must match claimed message")
            require(binding.get("expectedAmountBaseUnits") == claimed_msg["body"]["amountBaseUnits"], f"{vid}: binding amount must match claimed message")
            require(binding.get("expectedRecipient") == claimed_msg["expected"]["boundRecipient"], f"{vid}: binding recipient must match claimed message")
            require(binding.get("expectedMessageHash") == claimed_msg["messageHashKeccak256"], f"{vid}: binding message hash mismatch")
        else:
            require(exp.get("disposition") in ("reject", "pending_verification") and isinstance(exp.get("reasonCode"), str) and exp["reasonCode"], f"{vid}: malicious proof requires reject reasonCode")
            if case_kind == "substituted_other_transfer":
                require(signed_id != claimed_id, f"{vid}: substituted proof must use another message's signature")
                require(binding.get("expectedMessageHash") == claimed_msg["messageHashKeccak256"], f"{vid}: substituted binding hash mismatch")
                require(exp.get("reasonCode") == "ProofForDifferentTransfer" and exp.get("maySubmitReceive") is False, f"{vid}: substituted expected block mismatch")
            elif case_kind == "wrong_domain":
                require(binding.get("expectedSourceDomain") != claimed_msg["header"]["sourceDomain"] or binding.get("expectedDestinationDomain") != claimed_msg["header"]["destinationDomain"], f"{vid}: wrong_domain binding does not mismatch message")
                require(exp.get("reasonCode") == "WrongDomain" and exp.get("maySubmitReceive") is False, f"{vid}: wrong_domain expected mismatch")
            elif case_kind == "wrong_recipient":
                require(binding.get("expectedRecipient") != claimed_msg["expected"]["boundRecipient"], f"{vid}: wrong_recipient binding does not mismatch")
                require(exp.get("reasonCode") == "WrongRecipient" and exp.get("maySubmitReceive") is False, f"{vid}: wrong_recipient expected mismatch")
            elif case_kind == "amount_mismatch":
                require(binding.get("expectedAmountBaseUnits") != claimed_msg["body"]["amountBaseUnits"], f"{vid}: amount_mismatch binding does not mismatch")
                require(exp.get("reasonCode") == "AmountMismatch" and exp.get("maySubmitReceive") is False, f"{vid}: amount_mismatch expected mismatch")
            elif case_kind == "expired":
                require(att.get("expired") is True and att.get("fastExpired") is False, f"{vid}: expired flags mismatch")
                require(int(att["observedBlock"]) >= int(att["expirationBlock"]), f"{vid}: expired sample observedBlock must reach expirationBlock")
                require(exp.get("reasonCode") == "AttestationExpired" and exp.get("reattestAllowed") is True and exp.get("maySubmitReceive") is False, f"{vid}: expired expected mismatch")
            elif case_kind == "fast_expired":
                require(att.get("expired") is True and att.get("fastExpired") is True, f"{vid}: fast-expired flags mismatch")
                require(claimed_msg["header"]["minFinalityThreshold"] == 1000, f"{vid}: fast-expired must reference a Fast message")
                require(int(att["observedBlock"]) >= int(att["expirationBlock"]), f"{vid}: fast-expired observedBlock must reach expirationBlock")
                require(exp.get("reasonCode") == "FastAttestationExpired" and exp.get("reattestAllowed") is True and exp.get("maySubmitReceive") is False and exp.get("noReburn") is True, f"{vid}: fast-expired expected mismatch")
            elif case_kind == "already_consumed":
                require(dest.get("consumed") is True, f"{vid}: already_consumed flag missing")
                require(is_hex(dest.get("consumedTxHash", "")) and len(dest["consumedTxHash"]) == 66, f"{vid}: consumedTxHash invalid")
                require(dest.get("consumedMessageHash") == claimed_msg["messageHashKeccak256"], f"{vid}: consumedMessageHash mismatch")
                credit = dest.get("creditEvidence")
                require(isinstance(credit, dict) and credit.get("confirmed") is True, f"{vid}: already_consumed with credit must have confirmed credit evidence")
                if isinstance(credit, dict):
                    require(credit.get("recipient") == claimed_msg["expected"]["boundRecipient"], f"{vid}: consumed credit recipient mismatch")
                    require(credit.get("amountBaseUnits") == claimed_msg["body"]["amountBaseUnits"], f"{vid}: consumed credit amount mismatch")
                require(exp.get("reasonCode") == "AlreadyConsumed" and exp.get("maySubmitReceive") is False and exp.get("mayResendReceive") is False and exp.get("nextAction") == "report_completed", f"{vid}: already_consumed expected mismatch")
            elif case_kind == "missing_credit_evidence":
                require(dest.get("consumed") is True and dest.get("creditEvidence") is None, f"{vid}: missing credit sample must be consumed with null credit")
                require(len(dest.get("missingReasons", [])) > 0, f"{vid}: missing credit sample requires destinationEvidence.missingReasons")
                require(exp.get("disposition") == "pending_verification" and exp.get("reasonCode") == "MissingCreditEvidence", f"{vid}: missing credit disposition/reason mismatch")
                require(exp.get("maySubmitReceive") is False and exp.get("mayResendReceive") is False, f"{vid}: missing credit must not resubmit receive")
    for kind in required.get("proofs", {}).get("caseKinds", []):
        require(kind in proof_case_kinds, f"missing required malicious proof caseKind {kind}")

    # ---------- Iris ----------
    iris_vectors = [v for v in all_vectors if vector_file.get(v["id"]) == "iris/attestations.json"]
    iris_case_kinds: set[str] = set()
    for vec in iris_vectors:
        vid = vec["id"]
        val = vec.get("value", {})
        case_kind = val.get("caseKind")
        iris_case_kinds.add(case_kind)
        exp = val.get("expected", {})
        http = val.get("httpStatus")
        require(isinstance(http, int), f"{vid}: httpStatus must be int")
        require(isinstance(exp.get("classification"), str) and exp["classification"], f"{vid}: expected.classification required")
        require(isinstance(exp.get("nextAction"), str) and exp["nextAction"], f"{vid}: expected.nextAction required")
        require(exp.get("preserveProgress") is True, f"{vid}: Iris sample must preserve progress")
        require(exp.get("maySubmitReceive") is False or case_kind == "ready", f"{vid}: maySubmitReceive flag mismatch")
        req_msg = val.get("referenceMessageVectorId")
        if req_msg is not None:
            require(req_msg in message_by_id, f"{vid}: referenceMessageVectorId missing")
        req_proof = val.get("referenceProofVectorId")
        if req_proof is not None:
            require(req_proof in proof_by_id, f"{vid}: referenceProofVectorId missing")
        if case_kind == "pending":
            require(http == 200 and exp.get("classification") == "pending", f"{vid}: pending response mismatch")
            msgs = val.get("response", {}).get("messages", [])
            require(len(msgs) == 1 and msgs[0].get("status") == "pending" and msgs[0].get("attestation") is None, f"{vid}: pending message shape mismatch")
            require(exp.get("maySubmitReceive") is False and exp.get("reattestAllowed") is False and len(exp.get("missingReasons", [])) > 0, f"{vid}: pending expected mismatch")
            if req_msg in message_by_id and msgs:
                require(msgs[0].get("message") == message_by_id[req_msg]["rawHex"], f"{vid}: pending message bytes mismatch")
        elif case_kind == "pending_not_found":
            require(http == 404 and exp.get("classification") == "pending", f"{vid}: 404 pending classification mismatch")
            require(exp.get("maySubmitReceive") is False and len(exp.get("missingReasons", [])) > 0, f"{vid}: 404 pending missingReasons required")
        elif case_kind == "ready":
            require(http == 200 and exp.get("classification") == "ready" and exp.get("maySubmitReceive") is True and exp.get("reattestAllowed") is False, f"{vid}: ready expected mismatch")
            msgs = val.get("response", {}).get("messages", [])
            require(len(msgs) == 1 and msgs[0].get("status") == "complete", f"{vid}: ready response status mismatch")
            if msgs and req_msg in message_by_id and req_proof in proof_by_id:
                require(msgs[0].get("message") == message_by_id[req_msg]["rawHex"], f"{vid}: ready message bytes mismatch")
                require(msgs[0].get("attestation") == proof_by_id[req_proof]["attestation"]["attestationHex"], f"{vid}: ready attestation mismatch")
                require(proof_by_id[req_proof]["expected"]["disposition"] == "accept", f"{vid}: ready proof reference must be valid")
        elif case_kind in ("expired", "fast_expired"):
            require(http == 200 and exp.get("classification") == case_kind, f"{vid}: expired classification mismatch")
            require(exp.get("reattestAllowed") is True and exp.get("maySubmitReceive") is False, f"{vid}: expired must allow reattest only")
            require(exp.get("reasonCode") in ("AttestationExpired", "FastAttestationExpired"), f"{vid}: expired reasonCode mismatch")
            require(int(val.get("observedBlock", "0")) >= int(val.get("expirationBlock", "0")), f"{vid}: expired observedBlock must reach expirationBlock")
            if case_kind == "fast_expired":
                require(exp.get("noReburn") is True, f"{vid}: fast expired must forbid reburn")
            msgs = val.get("response", {}).get("messages", [])
            require(len(msgs) == 1 and msgs[0].get("status") == "complete", f"{vid}: expired response status mismatch")
            if msgs and req_msg in message_by_id and req_proof in proof_by_id:
                require(msgs[0].get("message") == message_by_id[req_msg]["rawHex"], f"{vid}: expired message bytes mismatch")
                require(msgs[0].get("attestation") == proof_by_id[req_proof]["attestation"]["attestationHex"], f"{vid}: expired attestation mismatch")
                require(proof_by_id[req_proof]["attestation"]["expired"] is True, f"{vid}: expired proof must be marked expired")
                if case_kind == "fast_expired":
                    require(proof_by_id[req_proof]["attestation"]["fastExpired"] is True, f"{vid}: fast expired proof flag missing")
        elif case_kind == "rate_limited":
            require(http == 429 and exp.get("classification") == "rate_limited", f"{vid}: rate limit status/classification mismatch")
            require(val.get("retryAfterSeconds") == 300 and val.get("headers", {}).get("retry-after") == "300", f"{vid}: rate limit retry-after must be 300")
            require(val.get("affectedService") == "iris" and exp.get("maySubmitReceive") is False, f"{vid}: rate limit affected service/flag mismatch")
            require(exp.get("reasonCode") == "RateLimited" and exp.get("reattestAllowed") is False, f"{vid}: rate limit reason mismatch")
    for kind in required.get("iris", {}).get("caseKinds", []):
        require(kind in iris_case_kinds, f"missing required Iris caseKind {kind}")

    # ---------- transfer records ----------
    record_vectors = [v for v in all_vectors if vector_file.get(v["id"]) == "records/transfer-records.json"]
    record_case_kinds: set[str] = set()
    for vec in record_vectors:
        vid = vec["id"]
        val = vec.get("value", {})
        case_kind = val.get("caseKind")
        record_case_kinds.add(case_kind)
        tr = val.get("transferRecord", {})
        exp = val.get("expected", {})
        runtime = val.get("runtime", {})
        dest = val.get("destinationEvidence", {})
        candidates = val.get("candidates")
        require(isinstance(candidates, list), f"{vid}: candidates must be list")
        for field in ("schemaVersion", "transferId", "routeId", "sourceRequestIdentity", "burnTxIdentity",
                      "messageIdentity", "verifiedFacts", "steps", "lastKnownFacts"):
            require(field in tr, f"{vid}: transferRecord.{field} missing")
        require(tr.get("routeId") in routes, f"{vid}: transferRecord route unknown")
        require(tr.get("schemaVersion") == "bridge-transfer/v1", f"{vid}: transferRecord schemaVersion mismatch")
        for field in ("overallStatus", "nextAction", "resumeAllowed", "allowedSteps", "forbiddenSteps",
                      "requiresSelection", "maySubmit", "mayReburn", "mayAutoSign", "missingReasons"):
            require(field in exp, f"{vid}: expected.{field} missing")
        require(exp.get("mayReburn") is False, f"{vid}: status/resume sample must never mayReburn")
        require(exp.get("mayAutoSign") is False, f"{vid}: status/resume sample must never mayAutoSign")
        require("burn" in exp.get("forbiddenSteps", []), f"{vid}: status/resume must forbid burn")
        req_msg = val.get("referenceMessageVectorId")
        if req_msg is not None:
            require(req_msg in message_by_id, f"{vid}: record referenceMessageVectorId missing")
            if req_msg in message_by_id and tr.get("messageIdentity") is not None:
                mi = tr["messageIdentity"]
                msg = message_by_id[req_msg]
                require(mi.get("nonce") == msg["header"]["nonce"] and mi.get("messageHash") == msg["messageHashKeccak256"], f"{vid}: record messageIdentity mismatch")
                require(mi.get("sourceDomain") == msg["header"]["sourceDomain"] and mi.get("destinationDomain") == msg["header"]["destinationDomain"], f"{vid}: record messageIdentity domains mismatch")
        if case_kind in ("source_pending_confirmation", "source_failed", "attestation_pending", "attestation_ready",
                         "attestation_expired", "fast_expired", "receive_pending_confirmation", "receive_failed"):
            require(exp.get("overallStatus") == case_kind, f"{vid}: overallStatus must match caseKind {case_kind}")
            require(exp.get("maySubmit") is False, f"{vid}: status/resume sample must not imply submit")
        if case_kind == "source_unknown":
            require(exp.get("overallStatus") == "source_unknown" and exp.get("nextAction") == "query_source_status", f"{vid}: source_unknown status/nextAction mismatch")
            require(exp.get("maySubmit") is False and exp.get("mayReburn") is False and exp.get("querySourceFirst") is True and exp.get("retainLocalSignature") is True, f"{vid}: source_unknown must preserve signature/query first/no reburn")
            require(len(exp.get("missingReasons", [])) > 0, f"{vid}: source_unknown requires missingReasons")
        if case_kind == "receive_unknown":
            require(exp.get("overallStatus") == "receive_unknown" and exp.get("nextAction") == "query_destination_status", f"{vid}: receive_unknown status/nextAction mismatch")
            require(exp.get("maySubmit") is False and exp.get("retainLocalSignature") is True and exp.get("queryDestinationFirst") is True, f"{vid}: receive_unknown must query destination first with retained signature")
        if case_kind in ("completed", "third_party_completed"):
            require(exp.get("overallStatus") == "completed" and exp.get("maySubmit") is False and exp.get("mayResubmitReceive") is False, f"{vid}: completed sample must forbid resubmit")
            require(dest.get("consumed") is True and isinstance(dest.get("creditEvidence"), dict) and dest["creditEvidence"].get("confirmed") is True, f"{vid}: completed requires consumed and confirmed credit evidence")
            require(exp.get("nextAction", "").startswith("report_completed"), f"{vid}: completed nextAction mismatch")
        if case_kind == "already_consumed_missing_credit":
            require(exp.get("overallStatus") == "pending_verification" and exp.get("reasonCode") == "MissingCreditEvidence", f"{vid}: consumed-missing-credit status/reason mismatch")
            require(dest.get("consumed") is True and dest.get("creditEvidence") is None and len(dest.get("missingReasons", [])) > 0, f"{vid}: consumed-missing-credit evidence mismatch")
            require(exp.get("maySubmit") is False and exp.get("mayResubmitReceive") is False, f"{vid}: consumed-missing-credit must not resubmit")
        if case_kind == "manual_intervention":
            require(exp.get("overallStatus") == "manual_intervention" and exp.get("nextAction") == "manual_review", f"{vid}: manual intervention status/nextAction mismatch")
            require(exp.get("noRefundPromise") is True and isinstance(exp.get("manualInstructions"), str) and exp["manualInstructions"], f"{vid}: manual intervention must include no-refund/manual instructions")
            require(isinstance(exp.get("reasonCode"), str) and exp["reasonCode"], f"{vid}: manual intervention reasonCode required")
        if case_kind == "multi_candidate":
            require(exp.get("requiresSelection") is True and exp.get("nextAction") == "select_candidate", f"{vid}: multi-candidate must require selection")
            require(len(candidates) >= 2, f"{vid}: multi-candidate must list at least 2 candidates")
            require(exp.get("maySubmit") is False and "guess_candidate" in exp.get("forbiddenSteps", []), f"{vid}: multi-candidate must forbid guessing")
            for cand in candidates:
                for cf in ("candidateId", "routeId", "sourceDomain", "destinationDomain", "nonce", "messageHash", "amountBaseUnits", "recipient"):
                    require(cf in cand, f"{vid}: candidate missing {cf}")
        if case_kind == "resume_locked_no_preview":
            require(runtime.get("signerAvailable") is False and runtime.get("signerLocked") is True and runtime.get("localPreviewAvailable") is False, f"{vid}: resume locked/no-preview runtime mismatch")
            require(exp.get("maySubmit") is False and exp.get("recreateCompletedSteps") is False, f"{vid}: resume locked must not resubmit/recreate completed steps")
            for forbidden in ("approve", "burn", "auto_sign", "auto_send"):
                require(forbidden in exp.get("forbiddenSteps", []), f"{vid}: resume locked must forbid {forbidden}")
            require("prepare_receive_preview" in exp.get("allowedSteps", []), f"{vid}: resume locked should allow new receive preview")
            require(exp.get("overallStatus") == "attestation_ready", f"{vid}: resume locked status mismatch")
        if case_kind == "preview_expired":
            require(exp.get("reasonCode") == "PreviewExpired" and exp.get("requiresResimulate") is True and exp.get("maySubmit") is False, f"{vid}: preview expired expected mismatch")
            require(runtime.get("localPreviewAvailable") is True and runtime.get("previewExpiresAt", "") <= runtime.get("clockNow", ""), f"{vid}: preview expiry runtime mismatch")
        if case_kind in ("attestation_expired", "fast_expired"):
            require(exp.get("reattestRequiresChainOp") is False and "reattest" in exp.get("allowedSteps", []), f"{vid}: expired record must reattest via Iris only without chain op")
        if case_kind == "source_failed":
            require("resimulate_burn_with_new_digest" in exp.get("allowedSteps", []), f"{vid}: source_failed must require new simulation/digest")
    for kind in required.get("records", {}).get("caseKinds", []):
        require(kind in record_case_kinds, f"missing required record caseKind {kind}")

    # ---------- final summary ----------
    if errors:
        print(f"FAIL: {len(errors)} bridge fixture validation error(s):")
        for err in errors[:80]:
            print(f"  - {err}")
        if len(errors) > 80:
            print(f"  ... and {len(errors) - 80} more")
        return 1
    print(
        f"validate_bridge_fixtures: OK "
        f"({len(all_vectors)} vectors: {real_count} real, {synth_count} synthetic; "
        f"{len(routes)} allowed routes, {len(message_by_id)} burn messages, {len(proof_vectors)} proofs, "
        f"{len(record_vectors)} transfer records; profiles non-interchangeable; all required negative vectors present; no secrets)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
