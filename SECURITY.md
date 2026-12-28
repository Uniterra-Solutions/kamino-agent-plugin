# Security Policy

## Supported versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes (current beta release line; `0.2.0-beta.1`) |
| Older / untagged builds | No |

This project is experimental and unaudited. There is no bug bounty or paid security program, and no guarantee that reported issues will be fixed within a specific timeframe.

## Reporting a vulnerability

Report security vulnerabilities privately through GitHub Security Advisories:

1. Go to https://github.com/Uniterra-Solutions/uniclaviger/security/advisories/new (repository **Uniterra-Solutions/uniclaviger**).
2. Describe the issue, affected version/commit, reproduction steps, and impact.
3. Do not include real secret keys, seed phrases, passphrases, or key files. Use placeholders or throwaway test material.

**Do not open public issues for signing, key handling, socket isolation, transaction authorization, or confirmation-digest vulnerabilities.** Public disclosure can put users' funds at risk. Wait for maintainer coordination before publishing details.

For non-security bugs and feature requests, use the GitHub issue templates in `.github/ISSUE_TEMPLATE/`.

## Security model summary

- **Simulate first by default.** Running a position-management command with no mode flag is identical to `--simulate-only`: it reads public chain data, builds and simulates a transaction, prints a report, and exits. It never reads or opens a signer socket, never signs, never sends, and never calls `getSignatureStatuses`.
- **Explicit confirmation gate.** Real execution requires the original command with the same parameters plus both `--execute` and `--confirm-digest <64 hex>`. The confirmation digest is bound to the canonical policy payload and preview; TTL is fixed at 300000 ms (300 seconds). Expiry, reuse, tampering, and clock regression are rejected. There is no `--yes`, TTY confirmation, stdin, environment-variable authorization, single-flag form, or skip-simulation switch.
- **Signer boundary.** `uniclaviger` never reads key files or passphrases, does not link OpenSSL, and connects only to the local Unix sign socket (`GetIdentity` / `SignMessage`) in execute mode. `uniclaviger-signer` is a separate process that owns encrypted key decryption, the unlocked cache, and the control socket (`Unlock` / `Lock` / `Status`). Sockets are local-only in a 0700 directory with 0600 socket files and peer UID checks.
- **Mainnet only.** Only real `mainnet-beta` is accepted for live reads and writes. `devnet` and `testnet` are rejected before any HTTP or RPC request.
- **Scope and Farm limits.** Scope-priced and stale/Farm restricted plans are always `SimulationOnly`: no executable preview is written, and `--execute` is refused with `ExecutionDisabled` before signing.
- **Unknown outcomes.** `unknown` retains the local signature; query `getSignatureStatuses` with that same signature before deciding and never automatically re-sign or swap transactions.

Full operational detail is in [docs/security.md](docs/security.md) and [docs/signing/README.md](docs/signing/README.md).

## Never share secrets

We will never ask you to paste a secret key, seed phrase, or passphrase into chat, an issue, a pull request, a CLI argument, an environment variable, or a repository file. Passphrase entry for `uniclaviger-signer unlock` is read only from `/dev/tty` (echo disabled) or an inherited file descriptor by the signer client itself. The optional macOS-only helper `skills/uniclaviger-signer/scripts/keychain-unlock.py` reads a fixed macOS Keychain item in memory and passes it to that inherited fd; it is not part of the CLI or Signer Host binary and does not bypass any lock or confirmation rule.

## Scope

In scope:

- Signer process isolation, key-file checks, passphrase handling, zeroization, optional macOS Keychain unlock helper, socket permission/peer checks, and unlocked-cache lifetime.
- Confirmation digest binding, preview storage/claim, TTL/clock handling, and execution authorization.
- Transaction planning, simulation, signing, send/resend, and status lookup logic.
- Sensitive-data leaks in output, errors, logs, audit events, or fixtures.
- Dependency and build-boundary regressions that would make `uniclaviger` link OpenSSL or key/control-socket code.

Out of scope:

- Risks that require an attacker with the same OS user account to already control the machine and process memory (see limitations).
- Losses from market movements, protocol behaviour, third-party RPC/API providers, compromised endpoints, or user-supplied wrong addresses/amounts.
- Issues in the read-only `vendor/` KLend reference snapshot or third-party dependencies without a demonstrated impact on this project.
- Recovery of lost keys or passphrases; there is no key-recovery or key-escrow feature.

## Security limitations

- **Experimental and unaudited:** the code and cryptography integration have not been independently audited. Use only with funds you can afford to lose.
- **Mainnet real sending unverified:** public mainnet unsigned simulation succeeded for the documented sample cases, but real mainnet signing, sending, and on-chain inclusion remain unproven for this release. Treat write execution as experimental.
- **Simulation is not a guarantee:** between simulation and fill there can be program upgrades, configuration changes, oracle/price moves, interest accrual, or concurrent operations. Fill-time outcomes may differ from the simulated report.
- **Same-UID trust domain:** while unlocked, the decrypted key resides in `uniclaviger-signer` process memory. A same-UID malicious program that can read process memory, attach a debugger, or access the control/sign sockets is not fully defended against. For stronger isolation, run `uniclaviger-signer` as a separate OS user.
- **Local sockets only:** sockets are Unix domain sockets in the local filesystem; there is no TCP listener and no remote signing service.
- **No hardware wallet or OS keychain signer provider:** the `hardware` provider is reserved and fails closed. No keychain signer provider, TPM, or Ledger integration exists. The optional macOS-only Keychain unlock helper only passes a Keychain-stored passphrase to `uniclaviger-signer unlock` over an inherited fd; it does not change the signer security model, and Keychain ACL/login-keychain/prompt behavior along with Python process memory remain same-UID trust-domain risks (default tests use a fake `security` shim and never touch a real Keychain item).
- **No standalone Farm operations:** no stake, unstake, claim, or reward command exists. Farm V2 sync is only an automatic, simulation-only extension inside restricted collateral/debt paths.
- **Not all OS storage threats are covered:** swap, hibernation, backups, and memory inspection can expose unlocked material. Use full-disk encryption, strong passphrases, and short idle timeouts, and lock the signer when finished.
- **No independent fee/risk guarantee:** the CLI enforces fixed fee/rent caps and policy checks, but it is not financial advice and does not guarantee transaction success, profitability, or protection from liquidation.
