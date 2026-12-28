# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Bridge canonical receive message binding and live receive simulation: `receive` simulation/prepare/compile, preview/digest binding, stored-preview and record validation, status/resume/reattest, and transfer-id/source-transaction lookup now use the effective canonical attested message identity (`attestedMessageId` last-known fact) and canonical raw attested message bytes after EVM/Solana source event-template reconciliation, while the immutable top-level record `messageId` stays unchanged and legacy records with top-level `burnTx: null` still resolve the confirmed burn from per-step `burn.tx`; genuine message/attestation mismatch or tampered identity remains fail-closed `invalid_attestation` with no digest, signer contact, or broadcast. Solana receive planning now uses the deployed TokenMessenger configured fee-recipient wallet (`4BPnUz…`) and USDC ATA (`6zNS…`) required by the on-chain handler even for zero-fee Standard transfers. Added scripted canonical receive/preview/status/mismatch tests plus the de-identified reconciled `receive-failed-attested` record fixture with manifest/validator provenance/hash checks, and recorded a real read-only `receive --simulate-only` acceptance (temporary store copy; exit 0, fresh digest, canonical message id, original record unchanged, zero signer/send).
- Bridge EVM submit-unknown reconciliation: EVM submit outcomes retain the locally computed signed transaction hash in the report and durable record (including the burn top-level `burnTx`) whenever a broadcast was accepted or genuinely ambiguous, while definite rejections keep the existing fail-closed classification and confirmation/signature gates are unchanged. `status` and `resume` now share one read-only reconciliation path that reads persisted per-step `burn.tx`/`approve.tx` (not only top-level `burnTx`), verifies source receipts and logs, resolves Iris identity/attestation (including EVM source event-template canonical message binding), updates status/next-step/message/verified facts idempotently, unsticks `approve_unknown`, and safely advances `resume`; failed/pending/not-found receipts and non-ready Iris stay fail-closed with no automatic re-sign, re-burn, or resend. Added scripted and real de-identified read-only Arbitrum/Iris capture fixtures under `fixtures/rpc/evm-bridge-reconcile/` with SHA-256/provenance validation (`scripts/validate_evm_reconcile_fixtures.py`) and transfer-id/source-tx lookup and idempotency tests.
- Bridge signed-after-submit diagnostics: definite EVM/Solana JSON-RPC or HTTP rejections after signing now report `submit_rejected` at stage `submit` (instead of generic `simulation_failed`) with bounded, de-identified `diagnostics` categories `rpc_rejected`/`http_rejected`/`transport_error`/`timeout`/`local_validation`/`precondition`/`malformed_response`, preserving RPC error code, message, bounded `rpcErrorData`, and HTTP status; transport/timeout still follow `submit_unknown` and simulation failures keep their fixed paths. EVM fee planning now uses latest block `baseFeePerGas` + `eth_maxPriorityFeePerGas` with 2x base-fee headroom to avoid Arbitrum `eth_gasPrice`-below-base-fee submit rejections.
- Bridge transfer records no longer persist complete signed transactions: the `eventFrozenSignedBytes` last-known fact was removed from the write path (only public event-account identity/signature and message digest remain), with record/preview signed-transaction and secret scans added. Legacy records are migrated backward-compatibly on load (sanitized in memory and atomically rewritten at the same revision when writable) and before any accepted CAS write, preserving other facts, immutable fields and revision semantics. Added real de-identified read-only Arbitrum RPC captures/validator under `fixtures/rpc/evm-bridge-submit/` and submit-diagnostic replay tests.

## [0.2.0-beta.1] - 2026-12-29

First beta of the 0.2 series: Circle CCTP V2 native-USDC cross-chain bridge between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta; dual-slot Solana/EVM signer; and project rename from kamino-agent-plugin to uniclaviger.

### Added

- **Cross-chain bridge (Circle CCTP V2 native USDC)**: four bidirectional routes between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta; CLI commands `routes`, `quote`, `prepare`, `approve`, `burn`, `status`, `resume`, `reattest`, and `receive`; independent `bridge-output/v1` schema/fixture; network-specific endpoints `--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL`, `--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL`, `--iris-url`/`UNICLAVIGER_IRIS_URL` with flag > env > public default and first non-blank invalid rejection (no Solana fallback); public RPC disclosure; default simulate-only and explicit `--execute --confirm-digest <64 hex>` with bridge digest domain `uniclaviger-bridge-confirmation/v1` and fixed 300000 ms execution-authority TTL.
- **Bridge crates**: `uniclaviger-component-bridge-transfer` and plugins `uniclaviger-cctp`, `uniclaviger-evm` (Ethereum Mainnet and Arbitrum One immutable profiles), and `uniclaviger-solana-cctp` (native-USDC ATA checks, message/event extraction, instruction planning, local Ed25519 verification, chain-neutral frozen signed bytes); workspace grows from 20 to 24 crates. `task-contract` adds separate `HostExclusiveBridgeRecordWrite` (`BridgeRecordTask`) and `HostExclusiveBridgePreviewWrite` (`BridgePreviewTask`) authorities; store adds `bridge-transfers/v1` durable records and `bridge-previews/v1` immutable previews.
- **Bridge previews/records and recovery**: immutable preview-by-digest with durable transfer-record `current_preview_digest` current-pointer CAS (only while unclaimed/unsigned/unbroadcast), re-simulation creates a new preview, at most one claim/signature under concurrency, zero broadcast on local verify failure, unknown never auto-re-burns/re-signs; status/resume/reattest work without signer/session/local preview, never redo approve/burn, require explicit `--message-id` for multiple candidates, handle third-party/already-consumed/expired proofs and destination credit evidence.
- **Dual-slot signer and ephemeral event account**: `uniclaviger-signer` keeps v1 Ed25519/Solana compatibility and adds v2 scheme/chain/slot/expected-identity/digest/capability envelopes; separate `solana_ed25519` and `evm_ecdsa` encrypted PKCS#8 key files, `--evm-key`/`--evm-public-key`/`--evm-address`, `--slot solana_ed25519|evm_ecdsa` unlock/lock/status, independent unlock state/timeouts/cooldown/audit, and no cross-slot authorization. Solana CCTP burn uses a persistent-keyless one-time in-memory Ed25519 event-account capability (300000 ms expiry, wiped/retired, not a slot, cannot sign arbitrary digests/EVM/other transfers, secret never leaves Signer Host memory); P0 does not reclaim event-account rent (display/manual guidance only).
- **Bridge skills and docs**: six shared bridge skills (`uniclaviger-bridge-{precheck,approve,burn,status,resume,receive}`), total twelve skills in plugin manifests/validator; `docs/bridge.md`; synced CLI/security/architecture/getting-started/signing/agent-plugin/README/CHANGELOG docs; offline `bridge_docs` and `bridge_compatibility` compatibility suites. Validator expects twelve skills.

### Changed

- Renamed the project, repository, plugin package, CLI binaries, crate packages, environment variables, skills, and local config paths from `kamino-agent-plugin` / `kamino-agent` / `kamino-signer` to `uniclaviger` / `uniclaviger-signer`; the integrated Kamino protocol references remain unchanged. The product is now Uniclaviger, an agent crypto wallet and protocol interaction toolkit.
- Existing `bind`/`query`/`positions`, the four position-management commands, `tx-output/v2`, `position-previews/v2`, v1 signer behavior, and old test vectors remain unchanged; `bridge-output/v1` and `bridge-previews/v1`/`bridge-transfers/v1` are independent contracts/namespaces.

### Fixed

- Bridge previews are immutable by digest and the durable transfer record's current preview pointer advances only by revision CAS while unclaimed, unsigned, and unbroadcast; duplicate signer-slot documentation text was removed.

### Notes

- Bridge verification is offline only (fixed fixtures, scripted RPC/Iris transports, fake signer, deterministic clock, fault injection). Mainnet real bridge signing/sending/on-chain inclusion, actual destination receive/credit, live Fast capacity, real chain fees, live Iris behavior, and public RPC stability are unproven/post-launch observations only, not release gates; no refund or arrival-time guarantee is made. P1/excluded features (auto ATA creation, rent reclaim, allowance cleanup/revocation, history UI, timed notifications, other assets/routes/hooks) are not offered.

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
