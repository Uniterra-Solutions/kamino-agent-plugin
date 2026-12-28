# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Renamed the project, repository, plugin package, CLI binaries, crate packages, environment variables, skills, and local config paths from `kamino-agent-plugin` / `kamino-agent` / `kamino-signer` to `uniclaviger` / `uniclaviger-signer`; the integrated Kamino protocol references remain unchanged. The product is now Uniclaviger, an agent crypto wallet and protocol interaction toolkit.

## [0.1.0] - 2026-12-26

Initial release.

### Added

- **Agent Plugins 1.0.0 package**: root `plugin.json` manifest, six Agent Skills under `skills/` (`kamino-agent-install`, `kamino-account-binding`, `kamino-portfolio`, `kamino-collateral`, `kamino-debt`, `kamino-signer`), and a skills-only/CLI installer script pair (`install.sh`, `install-skills.sh`).
- **Agent runtime installation support**: pi agent package manifest (`package.json`), opencode skills directory/configuration path, Muse native plugin manifest (`.muse-plugin/plugin.json`), DeepSeek Harness (dsh) skills layout, WorkBuddy Code / CodeBuddy Code plugin and marketplace manifests (`.codebuddy-plugin/`), Orca shared agent skills directory (`~/.agents/skills`), plus Claude Code and Codex marketplace manifests (`.claude-plugin/`, `.agents/plugins/`).
- **Rust workspace**: 20 crates across five layers (`kernel`, `data`, `components`, `plugins`, `host`) with two binaries, `kamino-agent` (CLI Host) and `kamino-signer` (independent Signer Host).
- **Local read-only wallet binding**: `bind`, `view`/`show`, `unbind`/`clear`, scope isolation by `--config <id>` and `--network`, local 0700/0600 binding storage, and rebind confirmation.
- **Read-only portfolio queries**: `query`/`positions` combining the Kamino Portfolio single `GET /portfolio/{wallet}` response (eight sections), KLend account scanning over RPC, and supplemental Metrics endpoints; `cli-output/v1` text/JSON output with `complete`/`partial`/`error` status, coverage, groups, positions, and explicit gaps.
- **Endpoint overrides**: `--rpc-url`/`KAMINO_RPC_URL`, `--portfolio-url`/`KAMINO_PORTFOLIO_URL`, and `--metrics-url`/`KAMINO_METRICS_URL` with CLI flag > environment variable > built-in default precedence and built-in mainnet defaults.
- **Position management commands**: `deposit-collateral`, `withdraw-collateral` (`--collateral-base-units` or `--all`), `borrow`, and `repay`; atomic Vanilla obligation creation on `deposit-collateral` when no obligation exists; fixed-cap `repay` without `--all`; first borrow of a new reserve on an existing collateralized obligation.
- **Simulate-first workflow and explicit confirmation**: default mode equals `--simulate-only`; real execution requires the original parameters plus `--execute --confirm-digest <64 hex>`; canonical confirmation digest (`kamino-write-confirmation/v2`, SHA-256), fixed 300000 ms (300 seconds) preview TTL, expiry and clock-regression rejection, local preview records under `position-previews/v2/` with locked CAS one-time claim, single-sign/no-resign execution, at most two explicit resends of the same frozen bytes, and `getSignatureStatuses` lookup where only `confirmed`/`finalized` with `err=null` counts as filled.
- **`tx-output/v2` output contract**: text and JSON projections from one sealed report, fixed status/exit-code mapping, nullable fields with field-by-field `missingReasons`, and sensitive-output scanning.
- **Scope oracle pricing**: verified single-segment spot/TWAP Scope support with same-batch Clock freshness; plans depending on Scope are capped at `SimulationOnly` (no preview, no digest/expiry, `--execute` refused with `ExecutionDisabled`).
- **Stale refresh and Farm V2 sync**: explicit stale-refresh safety conditions and automatic sync of existing delegated collateral Farm UserStates inside the existing-position Scope `SimulationOnly` path; no Farm Init and no standalone Farm operations.
- **Independent Signer Host**: `kamino-signer serve`/`unlock`/`lock`/`status`, OpenSSL EVP Ed25519 encrypted PKCS#8 support, separated sign and control Unix sockets with permission/peer checks, locked startup, idle timeout, explicit lock, key-file-change locking, failed-unlock cooldown, core-dump disabling, and zeroizing passphrase handling.
- **Documentation**: public README, documentation index, getting-started, agent plugin, CLI reference, security, architecture, and development guides; signing, Scope, stale/Farm, migration, and knowledge-base references; repository knowledge base (`AGENTS.md` per crate).
- **Offline verification and opt-in smoke**: offline test suite using public captures, synthetic replay scripts, fake signer servers, and scripted transports; opt-in ignored manual mainnet smoke tests (`KAMINO_RUN_MAINNET_SMOKE=1`) for read-only query and unsigned simulation only.

### Security

- CLI Host does not read key files or passphrases, does not link OpenSSL, and never connects to the Signer Host control socket; dependency-tree, binary-symbol, source-scan, and doctest boundaries enforce the split.
- Default and `--simulate-only` modes never resolve or open a signer socket, never call send/status methods, and never write preview records.
- Reports and errors avoid secret keys, passphrases, RPC credentials, raw URLs, socket paths, and complete signed transactions.

### Limitations

- Experimental and unaudited; use at your own risk.
- Mainnet real signing, sending, and on-chain inclusion are unproven; only mainnet unsigned simulation has been observed on the documented sample cases.
- Scope and stale/Farm restricted plans are simulation-only; standalone Farm operations are not supported; hardware wallet and OS keychain integration are not implemented.
- Only `mainnet-beta` is supported for real reads and writes; `devnet` and `testnet` are rejected.
