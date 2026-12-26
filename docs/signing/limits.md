# Security limits, zeroization, and verification methods

## Position-management execution boundary

Mainnet may explicitly send for real with `--execute --confirm-digest <64 hex>`, but **the default and `--simulate-only` only simulate, do not sign, do not send, and do not open the signer socket**. The legacy TTY confirmation and single `--confirm-digest` flow is invalid (old digest invalid; `--yes`/TTY/stdin/environment authorization all rejected). `borrow` allows a first borrow of a new reserve on an existing collateralized obligation; `repay` supports only a fixed cap, not `repay --all` (`repay --all` is unsupported).

- The CLI communicates with the independent `kamino-signer` only through the Unix sign socket `GetIdentity` / `SignMessage`; execute-mode socket selection is `--signer-socket` over `KAMINO_SIGNER_SOCKET`, and default/simulate modes ignore both and do not connect. The sign socket and control socket are separated; the CLI never connects to the control socket.
- Simulation-only still sends the public wallet address, obligation/market/reserve, and transaction intent to the selected RPC (default public mainnet endpoint `https://api.mainnet-beta.solana.com`; `--rpc-url` > `KAMINO_RPC_URL` > default, each layer trimmed, blank skipped, first non-blank invalid without fallback). `--portfolio-url` / `KAMINO_PORTFOLIO_URL` and `--metrics-url` / `KAMINO_METRICS_URL` are query-only, not for position-management commands.
- Confirmation digest domain is `kamino-write-confirmation/v2` (SHA-256 of the canonical payload), policy version `2`, TTL fixed at 300000 ms (300 seconds, `expiresAt = issuedAt + 300000 ms`, expires at exactly 300 seconds, rejects clock regression/backward time, execution does not reset the TTL). Local preview records live at `position-previews/v2/<digest>.json` (directory 0700, file 0600, inter-process lock and CAS single claim); the digest is a content identifier and cannot replace the signer or defend against same-UID malicious programs.
- After signing, check `getSignatureStatuses` (`searchTransactionHistory: true`) with the local signature; only `confirmed` or `finalized` with `err=null` may be marked `confirmed`; `processed` is never treated as filled. `unknown` (`submitted=null`) retains the local signature for lookup; query the same signature before deciding; never automatically re-sign or switch transactions; never claim filled before confirmed.

## Implemented protections

- **Process separation**: CLI (`kamino-agent`) and Signer Host (`kamino-signer`) are two independent binaries/processes. The CLI dependency tree, source code, and binary symbols contain no OpenSSL, key parser, Signer Host, or control protocol; the CLI connects only to the sign socket.
- **Key file permissions**: the key file must be a regular file (not symlink), owned by the Signer Host effective UID, mode 0600; the parent directory must be owner-only 0700 and not a symlink; opening uses `O_NOFOLLOW` and re-validates metadata; maximum 64 KiB.
- **Socket permissions**: socket parent directory 0700, socket file 0600, peer UID check; local Unix domain sockets only, no TCP listener.
- **Passphrase zeroization**: `PassphraseBytes` does not implement serialization, Debug/Display is always redacted, and explicit lock/drop overwrites with `zeroize`; unlock client and Signer Host control frame bodies are also held in zeroizing buffers and cleared immediately. Passphrases are never written to disk, env, argv, logs, or reports.
- **Immediate passphrase clearing after unlock decryption**: `unlock_key` zeroizes the passphrase buffer before returning on both success and failure.
- **Cache locking**: explicit lock, idle timeout (default 300 seconds), SIGTERM/SIGINT, and key file replacement/modification all drop the cached `EVP_PKEY` (released by OpenSSL) and return to `Locked`; after locking, `SignMessage` returns `SignerLocked`.
- **Failure limits**: unlock failure count and cooldown (default 5 attempts then 30 seconds) limit brute-force attempts; no decryption during cooldown.
- **Core dump**: Signer Host sets soft/hard `RLIMIT_CORE` to 0 at startup (failure fails closed `SignerUnavailable`), preventing core dumps from capturing unlocked keys.
- **mlock (best effort)**: `PassphraseBytes` attempts to call `mlock` on the passphrase buffer; on failure it still keeps the zeroizing buffer and fails closed on other conditions; this is best effort and does not guarantee locked pages.
- **No automatic retry**: Signer Host never automatically retries unlock, resends signatures, connects to external networks, parses transactions, or exports keys; the CLI signs once only through explicit `--execute --confirm-digest <64 hex>`, and after signing only sends the same frozen signed bytes (at most two explicit same-bytes resends after the initial send), never re-signs or switches transactions, and transport must not retry implicitly.
- **Hardware provider reservation**: protocol `provider=hardware` and error codes are reserved, not implemented in this release; any hardware request fails closed.

## Known limits (not currently guaranteed)

- **Memory exposure during the unlock window**: while `Unlocked`, the unlocked `EVP_PKEY` resides in Signer Host process memory (managed by OpenSSL; this release does not additionally call `mlock` on it). A same-UID malicious program that can ptrace/read process memory or `/proc/<pid>/mem` may still obtain the key during the window; idle timeout, explicit lock, and disabling core dumps only shorten exposure and are not equivalent to re-entering the passphrase per signature or a hardware wallet.
- **Passphrase briefly in memory and socket**: the unlock client process and Signer Host control frame briefly hold the passphrase before sending/decrypting; same-UID processes may observe memory or socket internal buffers at that moment. The control socket is 0600 + peer UID check but still belongs to the same UID trust domain.
- **Control socket reachable by same UID**: a same-UID program can send `Lock`/`Status` to the control socket and can send `SignMessage` while unlocked (still subject to protocol message length, digest, and network; signing still requires the CLI flow and confirmation digest policy, but the Signer Host itself does not verify the CLI-side confirmation UI).
- **Swap/hibernation/backup**: this release cannot prevent OS swap, hibernation to disk, or user backups of the encrypted key file. Use full-disk encryption, disable unsafe backups, and protect the PKCS#8 PEM with a strong passphrase.
- **OpenSSL dependency**: Signer Host links the system/build environment OpenSSL; versions older than 1.1.1 or missing Ed25519 capabilities fail closed at startup. Measured reference is local OpenSSL 4.1.1; other platform version matrices must be confirmed on target environments.
- **Encryption parameters not enforced**: this release does not enforce a PBKDF2 iteration minimum or restrict to a specific KDF; follow [key-generation.md](key-generation.md) to use modern PBES2 (AES-256-CBC/scrypt) and a strong passphrase, avoiding legacy parameters.
- **No hardware wallet/keychain integration**: no macOS Keychain, Linux Secret Service, TPM, Ledger, etc.; no plaintext keypair import or `kamino-signer init`.
- **Mainnet writes and residual risk**: explicit `--execute --confirm-digest <64 hex>` is the only real mainnet send path; default and `--simulate-only` only simulate. Between simulation and fill there may still be program upgrades, config changes, oracle/price moves, interest accrual, or concurrent operations; V2 borrow/repay main instructions have only `N`, no generic on-chain rate/LTV/deadline cap. There is no absolute fill-time guarantee; atomic protection needs a separate case. Mainnet real signing/sending/on-chain inclusion remain unproven in this release. All unconfirmed results remain `unknown` with the local signature retained; first query `getSignatureStatuses`, never automatically re-sign. The manual mainnet smoke (`KAMINO_RUN_MAINNET_SMOKE=1`) still only performs unsigned transaction `simulateTransaction` (`sigVerify:false`, `replaceRecentBlockhash:false`), does not read keys, does not connect to signer, does not sign, does not send, and does not call status; early refusal is recorded as incomplete simulation, program `err` as simulation failure, only a real pass reports success, and it is not a CI or release gate.

## Optional OS-level process isolation verification

Default tests do not run syscall tracing (to avoid platform tool differences and permission requirements); when extra evidence is needed you may manually use:

- **Linux `strace`**: observe files and sockets opened by `kamino-agent`, assert no key file or signer config file is opened and only the sign socket is connected (not the control socket). For example:
  `strace -f -e trace=openat,connect -o agent.trace kamino-agent ...`
- **macOS `fs_usage`**: use `sudo fs_usage -w -f filesys kamino-agent` to observe file opens; or use `dtruss` / Instruments to inspect network and file behavior.
- **Separate OS user**: run Signer Host as another OS user with the key directory 0700 owned by that user; run the CLI as a regular user so it can access only the sign socket (paths permitted by directory and socket permissions). If stronger isolation is needed, this is the deployment method recommended by the docs; currently the default runs as the same user.

## Baseline acceptance scan

`crates/host/cli/tests/signer_boundary_audit.rs`, `write_boundaries.rs`, and `position_docs.rs` verify offline in default `cargo test` (the two network tests in `mainnet_smoke.rs` are `#[ignore]`, require manual `KAMINO_RUN_MAINNET_SMOKE=1`, and are not a CI/release gate):

1. `cargo tree -p kamino-agent-host` and `-p kamino-agent-plugin-signer-client` contain no OpenSSL, key parser, Signer Host, or control client; only `plugins/openssl-signer` depends on OpenSSL at runtime, and `host/signer` uses OpenSSL only in dev-dependencies to dynamically generate test keys.
2. `kamino-agent` binary symbols/strings contain no OpenSSL key parsing, control protocol, or Signer Host symbols.
3. CLI-facing crate sources (data, components, signer-client, terminal, solana-tx, tx-submit, klend, host/cli) contain no passphrase, secret key, key path, key parsing, or control protocol types; `compile_fail` doctests reject importing control types and internal modules.
4. Repo tracked files contain no `.pem`/`.key`/keypair/`id.json`/passphrase names, no complete PEM secret-key block, and no Solana keypair/secret JSON shape.
