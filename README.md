# Uniclaviger

Uniclaviger is an agent crypto wallet and protocol interaction toolkit for Kamino Lend on Solana and Circle CCTP V2 native-USDC cross-chain transfers between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta. It ships Agent Plugins 1.0.0 skills plus a Rust CLI (`uniclaviger` / `uniclaviger-signer`) for read-only portfolio queries, simulate-first collateral and debt operations, and simulate-first bridge steps with explicit digest confirmation.

> **Experimental and unaudited software.** Use at your own risk. This project is not audited and makes no investment, financial, or security guarantee. Mainnet transactions are irreversible. Read [Security](#security-summary) and [docs/security.md](docs/security.md) before using any write command.

## Features

- **Agent plugin skills**: twelve Agent Skills for pi agent, opencode, muse, dsh, workbuddy, and orca (six Kamino/signer skills and six bridge skills), plus Claude Code and Codex marketplace manifests. Skills guide agents to call the local CLI binaries; there is no MCP server and no hooks, and no key files are handled. The optional macOS-only `uniclaviger-signer` Keychain helper only passes a Keychain-stored passphrase to the legacy `uniclaviger-signer unlock` over an inherited fd (Solana slot only, not the EVM slot). See [docs/agent-plugin.md](docs/agent-plugin.md) and [docs/signing/signer-host.md](docs/signing/signer-host.md).
- **Read-only portfolio**: local public-wallet binding (`bind`, `view`/`show`, `unbind`/`clear`) and read-only queries (`query`/`positions`) over the Kamino Portfolio API, KLend accounts, and supplemental Metrics endpoints with `cli-output/v1` JSON. See [docs/cli.md](docs/cli.md).
- **Simulate-first collateral and debt**: `deposit-collateral`, `withdraw-collateral`, `borrow`, and `repay`. The default mode is identical to `--simulate-only`; real submission requires the exact original command plus `--execute --confirm-digest <64 hex>`, a 64-hex confirmation digest, and a 300-second preview TTL. Output uses `tx-output/v2`. See [docs/cli.md](docs/cli.md).
- **Independent signer**: `uniclaviger-signer` owns secret key decryption and signing over a local Unix sign socket, with separate encrypted-key Solana Ed25519 and EVM secp256k1 slots, a v1-compatible/v2 protocol, and a one-time ephemeral Solana event-account capability for CCTP burns. `uniclaviger` never reads key files or passphrases and does not link OpenSSL. See [docs/signing/README.md](docs/signing/README.md).
- **Cross-chain bridge**: Circle CCTP V2 native USDC between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta. Commands: `routes`, `quote`, `prepare`, `approve`, `burn`, `status`, `resume`, `reattest`, `receive`. Write steps default to simulate-only and require the exact original command plus `--execute --confirm-digest <64 hex>` (bridge digest domain `uniclaviger-bridge-confirmation/v1`, fixed 300000 ms execution-authority TTL). Output uses the independent `bridge-output/v1` schema; old `tx-output/v2` and old commands are unchanged. Endpoints are network-specific (`--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL`, `--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL`, `--iris-url`/`UNICLAVIGER_IRIS_URL`) with no fallback to Solana settings; public RPCs see public addresses and transaction intent. Previews are immutable by digest under `bridge-previews/v1` with a durable record current pointer under `bridge-transfers/v1`; status/resume work without a signer or local preview. See [docs/bridge.md](docs/bridge.md). Mainnet real bridge signing/sending/inclusion, actual destination receive, and public RPC stability are unproven/post-launch observations only.
- **Scope oracle pricing and simulation-only mode**: when a plan depends on Scope pricing, or uses the stale/Farm simulation-only extension, it is capped at `SimulationOnly`: a simulation report is produced with no executable preview, and `--execute` is refused with `ExecutionDisabled` before signing. The single reviewed exception is an existing position on verified market `Btu8835...6Xdk` + USDC reserve `5rvXF...dDR` with the reviewed TWAP-disabled Scope spot shape and no Farm configuration; its normal executable digest/TTL/signer gate remains mandatory. See [docs/position-scope.md](docs/position-scope.md) and [docs/position-stale-farm.md](docs/position-stale-farm.md).

## Quick start

### Agent users

Install the CLI binaries first, then register the twelve skills with your agent runtime. Native plugin and marketplace paths, and all runtime-specific instructions, are in [docs/agent-plugin.md](docs/agent-plugin.md).

```sh
# Install the twelve skills for one runtime (or --agent all)
bash skills/uniclaviger-install/scripts/install-skills.sh --agent pi
# Supported values: pi, opencode, muse, dsh, workbuddy, orca, all
```

For Orca, `--agent orca` installs into the shared `~/.agents/skills` directory; verify with `orca skills installed` (or `orca skills installed --json`). No `orca-plugin.json` is shipped because Orca's native plugin format currently reserves `skills`.

### CLI users

Requirements: Rust stable with Rust 2024 edition support (`rustc >= 1.85`), `git`, and for `uniclaviger-signer` a C toolchain, `pkg-config`, and OpenSSL 1.1.1+ development files.

```sh
git clone https://github.com/Uniterra-Solutions/uniclaviger.git
cd uniclaviger
bash skills/uniclaviger-install/scripts/install.sh
```

The installer builds locked release binaries and installs `uniclaviger` and `uniclaviger-signer` into `~/.local/bin` without overwriting unconfirmed files; use `--cli-only` if OpenSSL development files are unavailable. Manual build steps, first read-only queries, and first simulate-only write examples are in [docs/getting-started.md](docs/getting-started.md).

## Security summary

- **Simulate first by default**: no mode flag and `--simulate-only` only simulate; they do not sign, do not send, do not open a signer socket, and never call `sendTransaction` or `getSignatureStatuses`.
- **Explicit confirmation**: real execution requires the original parameters plus `--execute --confirm-digest <64 hex>` after the user explicitly confirms the digest. The preview TTL is fixed at 300000 ms (300 seconds); expiry and clock regression are rejected. There is no `--yes`, TTY, stdin, or environment authorization path and no mode that skips simulation.
- **Signer isolation**: `uniclaviger` never reads key files or passphrases, does not link OpenSSL, and connects only to the local Unix sign socket in execute mode. `uniclaviger-signer` is a separate process that owns key decryption, the unlocked cache, and the control socket. The optional macOS-only Keychain unlock helper reads a fixed Keychain item only to feed `uniclaviger-signer unlock`; it does not bypass simulation, the confirmation digest gate, or the signer's same-UID limits.
- **Mainnet only**: only real `mainnet-beta` is supported for live Kamino reads/writes; `devnet` and `testnet` are rejected before any HTTP or RPC request. Bridge formal entries accept only Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta for the four approved native-USDC routes; other networks/routes/assets are rejected before signing.
- **Restricted plans**: all Scope and stale/Farm restricted plans outside the single verified market/reserve allowlist are `SimulationOnly`; they produce no executable preview and `--execute` returns `ExecutionDisabled` with zero effect. The verified allowlist only changes plan usage for its reviewed existing-position shape; all safety gates remain.
- **Unknown outcomes**: `unknown` retains the local signature/transaction identity; for position management query `getSignatureStatuses` for that same signature, for bridge preserve last-known facts and query status; never automatically re-sign or re-burn. Bridge previews are immutable by digest and the transfer record pointer moves only with revision CAS while unclaimed/unbroadcast; only a successful simulation with a saved preview yields a usable digest (300 seconds execution authority only).
- **Privacy**: never paste secret keys, seed phrases, or passphrases into chat, CLI arguments, environment variables, or repository files. Simulation-only still sends the public address and transaction intent to the selected RPC endpoint (including bridge public RPCs). See [SECURITY.md](SECURITY.md) and [docs/security.md](docs/security.md).

## Name

**Uniclaviger** is Latin *unus* ("one") + *clavis* ("key") + *gerere* ("to carry, bear"): "bearer of one key", expressing the single-key signing boundary between the agent and the chain. The roots are *unus* (one), *clavis* (key), and *gerere* (to carry or bear). Rejected alternatives: Uniclavis, Clavipons, Uniclavarium, Primiclavis, Clavifer, Claviporta, Clavicularius, Uniclave, Uniclavium, Claviger, Janus. The former name `kamino-agent-plugin` is retired and survives only in the CHANGELOG history and historical design records under `plans/`.

## Documentation

Start at the [documentation index](docs/README.md).

| Guide | What it covers |
| --- | --- |
| [docs/getting-started.md](docs/getting-started.md) | Prerequisites, build/install, verification, first read-only and simulate-only commands |
| [docs/agent-plugin.md](docs/agent-plugin.md) | Agent Plugins 1.0.0 package, twelve skills (Kamino/signer + bridge), runtime installation, validation |
| [docs/cli.md](docs/cli.md) | Complete CLI reference: global options, read-only commands, position management, bridge commands, output, errors, smoke |
| [docs/bridge.md](docs/bridge.md) | Cross-chain CCTP V2 bridge: routes, commands, endpoint policy, `bridge-output/v1`, previews/records, dual-slot signer, limits |
| [docs/security.md](docs/security.md) | Public security model, confirmation flow, signer boundary, honest limitations |
| [docs/signing/README.md](docs/signing/README.md) | Signing boundary and Signer Host operations, key generation, limits |
| [docs/architecture.md](docs/architecture.md) | Five-layer architecture, 24 crates, contracts, task state machine model |
| [docs/development.md](docs/development.md) | Toolchain, checks, tests, plugin validation, documentation and knowledge-base workflow |
| [docs/position-scope.md](docs/position-scope.md) | Scope pricing support, `SimulationOnly`, synthetic replay boundary |
| [docs/position-stale-farm.md](docs/position-stale-farm.md) | Stale refresh and KLend V2 Farm automatic sync (`SimulationOnly`) |
| [docs/position-output-migration.md](docs/position-output-migration.md) | Output migration to `tx-output/v2`, nullable fields, exit codes |
| [docs/knowledge-base-index.md](docs/knowledge-base-index.md) | Repository knowledge base index (`AGENTS.md` per crate) |
| [plans/README.md](plans/README.md) | Historical design and planning records |

## Repository layout

The Rust workspace is split into **24 crates** across five layers in `crates/<layer>/<crate>`: `kernel`, `data`, `components`, `plugins`, and `host`; it expanded from the original 20 crates with the cross-chain bridge component/plugins. Dependencies point inward; plugins do not depend on each other or on host, and host is the only assembly layer. `host` provides two independent binaries: `uniclaviger` (CLI Host) and `uniclaviger-signer` (Signer Host).

```text
crates/
  kernel/form              form macros and validation (uniclaviger-kernel)
  data/shared              pure boundary data and contracts (uniclaviger-data)
  components/              task-contract, wallet-binding, positions-query,
                           position-reconcile, write-transaction, bridge-transfer
  plugins/                 portfolio, klend, metrics, scope, rpc, solana-tx,
                           tx-submit, cctp, evm, solana-cctp, signer-client,
                           openssl-signer, store, terminal
  host/cli                 uniclaviger CLI Host (uniclaviger-host)
  host/signer              uniclaviger-signer Signer Host (uniclaviger-host-signer)
skills/                    twelve Agent Skills (six Kamino/signer, six bridge), installer scripts, and optional macOS Keychain unlock helper
docs/                      public guides and technical references
plans/                     historical design and planning records
contracts/                 frozen JSON schemas and field catalogs
fixtures/                  offline public captures, synthetic replay scripts, test fixtures
vendor/                    KLend reference snapshot, excluded from the workspace and build
scripts/                   plugin/skill validation script
```

See [docs/architecture.md](docs/architecture.md) for the complete crate table, dependency rules, and contract boundaries.

## Contributing, security, and license

- Contributions: [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- Security policy and vulnerability reporting: [SECURITY.md](SECURITY.md).
- License: [MIT](LICENSE), Copyright (c) 2026 Uniterra Solutions.
- Repository: https://github.com/Uniterra-Solutions/uniclaviger
- Historical design records in [plans/](plans/README.md) are kept for traceability; they describe past decisions and are not current user instructions.
