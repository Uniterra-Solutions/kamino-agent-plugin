# Key generation and OpenSSL PKCS#8 format

The Signer Host supports two independent key slots, and each slot's secret key may exist only as **encrypted PKCS#8 PEM** (`ENCRYPTED PRIVATE KEY`):

- **Solana slot (`solana_ed25519`)**: **Ed25519** key. The public address is the canonical Base58 of the 32-byte Ed25519 public key and is compatible with `WalletAddress`.
- **EVM slot (`evm_ecdsa`)**: **secp256k1** ECDSA key. The public key is the uncompressed `x||y` coordinates (64 bytes, canonical lowercase `0x` hex); the EVM address is the last 20 bytes of Ethereum Keccak-256 of those 64 bytes (canonical lowercase `0x` hex).

The two slots use separate encrypted key files, public identities, unlock states, and capabilities. The following commands only demonstrate operation; replace paths and public keys with placeholders, and **never write any real key or passphrase into the repo, args, env, logs, fixtures, or shell history**.

## Generating an encrypted key (OpenSSL CLI for key management only)

Operate in a directory readable/writable only by you (0700). Prefer letting OpenSSL interactively prompt for the passphrase (do not use `-pass pass:<string>`, avoiding passphrase in argv or history):

```sh
umask 077
mkdir -p "$HOME/.uniclaviger-signer"
chmod 700 "$HOME/.uniclaviger-signer"
openssl genpkey -algorithm ED25519 -aes-256-cbc \
  -out "$HOME/.uniclaviger-signer/key.pem"
chmod 600 "$HOME/.uniclaviger-signer/key.pem"
```

- This single step directly produces an encrypted PKCS#8 PEM without first writing a plaintext key to disk.
- Local OpenSSL 4.1.1 observed output is PBES2 + PBKDF2-HMAC-SHA256 + AES-256-CBC, with PBKDF2 iteration defaulting to the OpenSSL default (e.g. 2048); for higher iterations you may re-encrypt in a trusted environment with `openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -iter <n>` (again using an interactive prompt or protected passphrase source; never put the passphrase in argv).
- OpenSSL-supported PKCS#8 v2 encryption such as `-scrypt` is also possible; decryption is handled by OpenSSL EVP and does not implement KDFs itself.
- After generating the key do not back it up to version control or cloud plaintext directories; during rotation atomically replace with a new file and destroy the old key. This release does not provide a `uniclaviger-signer init` subcommand or plaintext keypair import (use OpenSSL).

## Obtaining the public key and converting to Base58

Signer Host needs the configured public key `--public-key <base58>`. First export SPKI DER with OpenSSL; the last 32 bytes are the Ed25519 raw public key:

```sh
openssl pkey -in "$HOME/.uniclaviger-signer/key.pem" -pubout -outform DER \
  -out "$HOME/.uniclaviger-signer/key.pub.der"
```

Then Base58-encode the last 32 bytes of DER with any trusted tool (do not paste secret keys into public logs; public keys are public data). For example, a pure Python snippet:

```python
import sys
ALPH = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
raw = open(sys.argv[1], "rb").read()[-32:]
n = int.from_bytes(raw, "big")
out = ""
while n:
    n, r = divmod(n, 58)
    out = ALPH[r] + out
pad = 0
for b in raw:
    if b == 0:
        pad += 1
    else:
        break
print("1" * pad + out)
```

```sh
python3 pubkey_to_base58.py "$HOME/.uniclaviger-signer/key.pub.der"
```

`key.pub.der` contains only the public key and may be kept; `key.pem` must remain 0600 with parent directory 0700. The public key may also be written directly into Signer Host private configuration.

## Generating an encrypted EVM slot key (secp256k1)

Operate in the same owner-only 0700 directory as the Solana key, but use a separate file path (for example `evm-key.pem`) and let OpenSSL prompt for the passphrase interactively:

```sh
umask 077
mkdir -p "$HOME/.uniclaviger-signer"
chmod 700 "$HOME/.uniclaviger-signer"
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:secp256k1 -aes-256-cbc \
  -out "$HOME/.uniclaviger-signer/evm-key.pem"
chmod 600 "$HOME/.uniclaviger-signer/evm-key.pem"
```

This directly produces an encrypted PKCS#8 PEM without first writing a plaintext key file. Do not use `-pass pass:<string>`; use the interactive prompt or a protected passphrase source so the passphrase is never in argv or shell history. You may re-encrypt with modern PBES2/KDF parameters using `openssl pkcs8 -topk8 ...` in a trusted environment as for the Ed25519 key; the Signer Host enforces the encrypted PKCS#8 PEM structure and rejects unencrypted/wrong-type keys.

Export the public key and derive the Signer Host identity values:

```sh
openssl pkey -in "$HOME/.uniclaviger-signer/evm-key.pem" -pubout -outform DER \
  -out "$HOME/.uniclaviger-signer/evm-key.pub.der"
```

For secp256k1, the SubjectPublicKeyInfo DER ends with the 65-byte uncompressed point `0x04 || x || y`. Drop the leading `0x04` to get the 64-byte `EvmPublicKey` and compute the Ethereum address as the last 20 bytes of **Ethereum Keccak-256** (original Keccak padding, not NIST SHA3-256) over those 64 bytes. Example with a trusted Python Keccak implementation (for example `pycryptodome` `Crypto.Hash.keccak`; use any independently trusted Keccak-256 tool if unavailable):

```python
import sys
from Crypto.Hash import keccak

raw = open(sys.argv[1], "rb").read()
# SubjectPublicKeyInfo ends with 0x04 || x || y (65 bytes) for secp256k1.
assert len(raw) >= 65 and raw[-65] == 0x04, "unexpected secp256k1 SPKI"
x_y = raw[-64:]
k = keccak.new(digest_bits=256)
k.update(x_y)
address = "0x" + k.digest()[-20:].hex()
print("evm-public-key=0x" + x_y.hex())
print("evm-address=" + address)
```

Pass the printed `--evm-public-key` and `--evm-address` values with `--evm-key "$HOME/.uniclaviger-signer/evm-key.pem"` when starting `uniclaviger-signer serve`. Never put the key file content or passphrase into arguments, environment variables, logs, records, or chat. Keep `evm-key.pem` mode 0600 in a 0700 directory and never commit it.

## Formats and limits accepted by this release



The same encrypted-file and permission rules apply to both slots:

- The file must exist, be a regular file (reject symlinks), owned by the Signer Host effective UID, with no group/other permission bits (in practice 0600); the parent directory must have the same owner, not be a symlink, and have no group/other bits (0700). The key path must be absolute, contain no NUL, and be distinct from the other slot's key path; maximum 64 KiB.
- The content must be **exactly one** PEM block headed by `-----BEGIN ENCRYPTED PRIVATE KEY-----` and ended by `-----END ENCRYPTED PRIVATE KEY-----`; reject unencrypted `BEGIN PRIVATE KEY`, multiple PEM blocks, traditional PEM, `Proc-Type`/`DEK-Info` legacy headers, non-UTF-8/non-PEM/bad Base64/corrupt files.
- After decryption the Solana slot key must be Ed25519 and the EVM slot key must be secp256k1 EC; RSA, X25519, P-256, the wrong slot's key type, or plaintext/unencrypted keys always fail closed (`KeyUnreadable`).
- The derived public identity must equal the configured identity: Ed25519 public key equals `--public-key` for the Solana slot; secp256k1 `x||y` public key and derived Ethereum address equal `--evm-public-key` and `--evm-address` for the EVM slot. Otherwise return `SignerIdentityMismatch` and remain `Locked` without caching the key.
- This release does not additionally enforce a PBKDF2 iteration minimum or specific KDF parameters; security depends on the OpenSSL encryption parameters and strong passphrase you use. Use modern PBES2 (AES-256-CBC/scrypt) with a sufficiently strong passphrase and avoid legacy encryption.
- Passphrase maximum length 1,024 bytes, non-empty, no NUL; decryption errors return only fixed `WrongPassphrase` or `KeyUnreadable`, without OpenSSL stderr details.

## Ephemeral Solana event accounts (not key files)

Solana CCTP burn execution does not use a persistent event-account key file. The Signer Host generates a one-time in-memory Ed25519 event-account capability key through the closed `AllocateEventTask`/`GenerateEventKeyTask`/`GenerateHandleTask` operations bound to one transfer id, burn step, Solana mainnet-beta, public key, one-time handle, and 300000 ms expiry; signing goes only through the single closed `SignEventTask` operation (backed by openssl-signer `SignEventTask`), which signs only the frozen burn transaction digest after the handle/binding/lifecycle authorization and wipes the key immediately after use, with expiry/process-end/retirement wiping remaining keys through the single closed `RetireEventTask` operation. Do not generate, store, import, or back up an event-account key; there is no key file for it, it is not a signer slot, and P0 does not reclaim event-account rent (display and manual guidance only; reclaim using the original rent payer is P1).

## Things that must not be placed in the repo

- Any `.pem`/`.key`/keystore/Solana keypair `id.json`, EVM key file, or other plaintext key material.
- Any real passphrase, `.env`, or literal passphrase in a shell script.
- Tests may generate temporary keys and throwaway passphrases dynamically at runtime in a private temporary directory and delete them after tests; boundary tests scan the repo and reject real key/keypair shapes.
