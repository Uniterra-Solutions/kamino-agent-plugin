# Key generation and OpenSSL PKCS#8 format

This release supports only **Ed25519** keys, and the secret key may exist only as **PKCS#8 v1 encrypted PEM** (`ENCRYPTED PRIVATE KEY`). The public address is the canonical Base58 of the 32-byte Ed25519 public key and is compatible with `WalletAddress`. The following commands only demonstrate operation; replace paths and public keys with placeholders, and **never write any real key or passphrase into the repo, args, env, logs, fixtures, or shell history**.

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

## Formats and limits accepted by this release

`plugins/openssl-signer` checks at unlock:

- The file must exist, be a regular file (reject symlinks), owned by the Signer Host effective UID, with no group/other permission bits (in practice 0600); the parent directory must have the same owner, not be a symlink, and have no group/other bits (0700). The key path must be absolute and contain no NUL; maximum 64 KiB.
- The content must be **exactly one** PEM block headed by `-----BEGIN ENCRYPTED PRIVATE KEY-----` and ended by `-----END ENCRYPTED PRIVATE KEY-----`; reject unencrypted `BEGIN PRIVATE KEY`, multiple PEM blocks, traditional PEM, `Proc-Type`/`DEK-Info` legacy headers, non-UTF-8/non-PEM/bad Base64/corrupt files.
- After decryption the key must be Ed25519; RSA, X25519, or other key types always `KeyUnreadable`.
- The decrypted public key must equal Signer Host's configured `--public-key`, otherwise `SignerIdentityMismatch` and remain `Locked`.
- This release does not additionally enforce a PBKDF2 iteration minimum or specific KDF parameters; security depends on the OpenSSL encryption parameters and strong passphrase you use. Use modern PBES2 (AES-256-CBC/scrypt) with a sufficiently strong passphrase and avoid legacy encryption.
- Passphrase maximum length 1,024 bytes, non-empty, no NUL; decryption errors return only fixed `WrongPassphrase` or `KeyUnreadable`, without OpenSSL stderr details.

## Things that must not be placed in the repo

- Any `.pem`/`.key`/keystore/Solana keypair `id.json` or other plaintext key material.
- Any real passphrase, `.env`, or literal passphrase in a shell script.
- Tests may generate temporary keys and throwaway passphrases dynamically at runtime in a private temporary directory and delete them after tests; boundary tests scan the repo and reject real key/keypair shapes.
