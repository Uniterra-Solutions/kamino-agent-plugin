# Development guide

This guide covers local tooling, required checks, plugin validation, documentation checks, and the knowledge-base workflow for `uniclaviger`.

## Toolchain

- Stable Rust with Rust 2024 edition support (`rustc >= 1.85`) and Cargo.
- `rustfmt` and Clippy (`rustup component add rustfmt clippy`).
- `git`.
- Python 3 for `scripts/validate-agent-plugin.py` and the optional macOS Keychain unlock helper `skills/uniclaviger-signer/scripts/keychain-unlock.py`.
- For building `uniclaviger-signer`: a C toolchain, `pkg-config`, and OpenSSL 1.1.1+ development files with Ed25519 support.
- No real keys, seed phrases, passphrases, or OS keychain entries are needed for development or tests. Tests generate throwaway keys at runtime in private temporary directories.

Workspace settings live in the root `Cargo.toml` (`edition = "2024"`, `resolver = "3"`, `publish = false`). `vendor/` is excluded from the workspace and build; do not modify or commit generated build output there.

## Cargo checks

Run from the repository root:

```sh
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked
cargo test --locked --workspace --all-targets
cargo test --locked --workspace --doc
```

Notes:

- Always use `--locked`; do not bypass the lockfile.
- The default test suite is fully offline: fake signer servers generate ephemeral test keys at runtime, RPC/HTTP transports are scripted, and fixtures contain public or synthetic data. The macOS Keychain helper tests (`crates/host/signer/tests/keychain_unlock.rs`) use a temporary generated encrypted key, a throwaway test passphrase, and a fake `security` shim placed first on `PATH`; they never touch a real OS keychain item or real signer key.
- Four tests in `crates/host/cli/tests/mainnet_smoke.rs` (including the read-only Solana bridge burn simulate-only smoke and the read-only Iris attestation header smoke) are `#[ignore]` and require explicit `UNICLAVIGER_RUN_MAINNET_SMOKE=1`. They are manual observation only and not CI; release checklist requires running the read-only bridge simulation smoke and the Iris attestation smoke once manually and recording observation. See [docs/cli.md](cli.md#tests-and-manual-mainnet-smoke).
- Boundary tests (`crates/host/cli/tests/boundaries.rs`, `write_boundaries.rs`, `signer_boundary_audit.rs`) enforce crate dependency direction, public surfaces, new bridge plugin/component boundaries, and the signing boundary; docs-consistency tests live in `crates/host/cli/tests/position_docs.rs`, `bridge_docs.rs`, `bridge_compatibility.rs`, and `crates/plugins/terminal/tests/write_projection.rs`.
- Offline fixture validators: run `python3 scripts/validate_bridge_fixtures.py`, `python3 scripts/validate_iris_http_fixtures.py`, `python3 scripts/validate_evm_submit_fixtures.py`, and `python3 scripts/validate_evm_reconcile_fixtures.py` (all fully offline, standard library only). The Iris validator checks the real `fixtures/iris-http/` HTTP 403/ready/pending captures and read-only status evidence provenance/SHA-256 and secret policy; the EVM submit validator checks the real read-only Arbitrum fee/state/error captures and the labelled synthetic `eth_sendRawTransaction` rejection vector under `fixtures/rpc/evm-bridge-submit/` with SHA-256/provenance/secret policy; the EVM reconcile validator checks the real read-only Arbitrum approve/burn receipts, Iris pending capture, de-identified burn_unknown/approve_unknown records and labelled synthetic reconcile vectors under `fixtures/rpc/evm-bridge-reconcile/` with SHA-256/provenance/secret policy.

## Plugin and skill validation

Run:

```sh
python3 scripts/validate-agent-plugin.py
```

It checks:

- root `plugin.json` (Agent Plugins 1.0.0 schema, name, version, license, author, homepage, repository, and no custom `skills` field);
- Claude Code and Codex marketplace manifests (`.claude-plugin/`, `.agents/plugins/`);
- pi package manifest (`package.json`: version, license, author, `pi-package` keyword, `pi.skills: ["./skills"]`);
- Muse native manifest (`.muse-plugin/plugin.json`: schema version, name, and all twelve expected skill entries);
- WorkBuddy Code / CodeBuddy Code plugin and marketplace manifests (`.codebuddy-plugin/`);
- every `skills/<name>/SKILL.md` (exactly the twelve expected skills): standard frontmatter fields, lowercase kebab-case name matching its directory, description length limit (1024 characters), English-only content, non-empty body, fewer than 500 lines;
- `install.sh` and `install-skills.sh` exist, are executable, contain the expected locked release build/skills-target options (including `orca`), and never use `cargo install`;
- README, `docs/agent-plugin.md`, and the install skill document the Orca shared agent skills path (`--agent orca`, `orca skills installed`, no shipped `orca-plugin.json`).

## Installer and skills-install checks

The installer scripts are shell scripts; verify them with temporary directories so you never overwrite real agent configuration:

```sh
tmp="$(mktemp -d)"

# CLI install script help and argument validation (do not install into your real prefix)
bash skills/uniclaviger-install/scripts/install.sh --help
bash skills/uniclaviger-install/scripts/install-skills.sh --help

# Skills-only install for one runtime into an isolated target (symlink, then idempotent repeat)
bash skills/uniclaviger-install/scripts/install-skills.sh \
  --agent pi --target-dir "$tmp/pi-skills" --link
bash skills/uniclaviger-install/scripts/install-skills.sh \
  --agent pi --target-dir "$tmp/pi-skills" --link

# Copy mode and conflict refusal check for a different checkout-free target
bash skills/uniclaviger-install/scripts/install-skills.sh \
  --agent opencode --target-dir "$tmp/opencode-skills" --copy
rm -rf "$tmp"
```

Expected behaviour: the script prints every destination path, leaves matching existing entries untouched, and refuses to overwrite different entries in a non-interactive shell unless `--overwrite` is passed. `--agent all` selects pi, opencode, muse, dsh, workbuddy, and orca; muse and orca both target `~/.agents/skills`, so selecting both is idempotent.

## Documentation and link checks

- Write all public documentation in English; keep technical identifiers, commands, flags, JSON fields, error codes, links, and mermaid structures exact.
- Update [docs/README.md](README.md) when adding or moving guides, and fix relative links in the same change.
- Keep internal governance jargon (approval notes, internal decision IDs) out of public docs; state public behaviour rules and honest limitations instead.
- Do not claim unverified results. Mainnet real signing/sending/on-chain inclusion remain unproven; distinguish offline, synthetic, and unsigned-simulation evidence.
- Before opening a pull request, verify every relative Markdown link target exists. One simple approach is a small Python check over tracked Markdown files that ignores external URLs and `#` anchors:

```sh
python3 - <<'PY'
import pathlib, re, subprocess
root = pathlib.Path(".")
files = subprocess.check_output(["git", "ls-files", "*.md"], text=True).splitlines()
missing = []
for name in files:
    path = root / name
    text = path.read_text(encoding="utf-8")
    for target in re.findall(r"\]\(([^)]+)\)", text):
        target = target.strip()
        if not target or target.startswith(("#", "http://", "https://", "mailto:")):
            continue
        target = target.split("#", 1)[0]
        if not target:
            continue
        resolved = (path.parent / target).resolve()
        if not resolved.exists():
            missing.append((name, target))
if missing:
    raise SystemExit("\n".join(f"{src}: {dst}" for src, dst in missing))
print(f"ok: checked {len(files)} markdown files")
PY
```

- Also check that public docs contain no unintended CJK text and no personal identifiers; keep scripts and generated fixture READMEs unchanged when their hashes are asserted by tests.

## Knowledge base and `AGENTS.md` updates

- The repository knowledge base consists of the root [AGENTS.md](../AGENTS.md), per-crate `AGENTS.md` files under `crates/<layer>/<crate>/AGENTS.md`, and the shortest guide in [docs/knowledge-base-index.md](knowledge-base-index.md).
- Root `AGENTS.md` holds the project overview, 24-crate index, contracts, bridge/position limits, and evidence paths; it does not repeat member branch tables.
- Each crate's `AGENTS.md` contains a branch table and mermaid selection diagrams inside the `study` block. Those generated sections are maintained by the `engineering-judgement-toolkit/manage-repo-knowledge-base` script, not edited by hand.
- After changing a crate's observable branches or behaviour, run the skill script with `--diff` on that unit, re-judge only affected rows, fill them with `--write --prune`, and run `--diff` again to confirm no missing rows. Follow the full tool and field rules in the skill (`engineering-judgement-toolkit/skills/manage-repo-knowledge-base/`).
- This repository's `machine!` DSL (`initial`/`states`/`terminal`/`events`/`open`/`transitions`, optional explicit `reject`/`ignore` cell sections) is not expanded by the scanner (`machine_tables: 0`); legal state-machine transitions are defined by each crate's `src/task.rs` / `*_task.rs` source, and tables never fabricate transition rows. Validation distinguishes missing cells, unreachable states, duplicate cells, same-cell re-targeting, and untyped/undeclared rejections; multiple events of one state may target the same state, and explicit reject/ignore cells keep `State::step` returning `None`.
- Update documentation links and the root `AGENTS.md` operational-docs pointers when documentation is moved or renamed.
- Bridge documentation (`docs/bridge.md`, `docs/cli.md`, `docs/security.md`, `docs/architecture.md`, `docs/getting-started.md`, `docs/signing/*`, `README.md`, `CHANGELOG.md`) is verified against the real CLI/schema/exit-code contract by `crates/host/cli/tests/bridge_docs.rs` and `bridge_compatibility.rs`; update them together with any bridge behavior change.
- Knowledge-base state after I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f and I11f: root `AGENTS.md` and `docs/knowledge-base-index.md` include the 24-crate map and bridge contracts. The generated per-crate branch table for `crates/plugins/solana-cctp` was refreshed through I26c (338 branch rows / 31 test rows); `crates/components/bridge-transfer` was refreshed in I24a; the current crates were refreshed with `branch_map_rust.py --diff/--write` and re-judged through I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b and I11f with final `--diff` clean for affected crates; I17d generated branch maps were refreshed with `branch_map_rust.py --write --prune` and re-judged (write-transaction 449 branch rows / 44 test rows, host 1503 / 340), and only the literal I17d Verify tests were run; I18a refreshed the store (562 branch rows / 81 test rows) and host (1503 / 340) generated maps with re-judged new rows and clean `--diff`, running only the literal I18a Verify tests; I18b refreshed the store (593 branch rows / 81 test rows) and host (1508 / 340) generated maps with re-judged new rows and clean `--diff`, running only the literal I18b Verify tests; I18c refreshed the store (614 branch rows / 81 test rows) and host (1511 / 340) generated maps with re-judged new rows and clean `--diff`, running only the literal I18c Verify tests; I18d refreshed the store (634 branch rows / 81 test rows) and host (1514 / 340) generated maps with re-judged new rows and clean `--diff`, running only the literal I18d Verify tests; I18e refreshed the store (651 branch rows / 81 test rows) and host (1515 / 340) generated maps with re-judged new rows and clean `--diff`, running only the literal I18e Verify tests; I19a refreshed write-transaction (449 / 44), tx-submit (249 / 44) and host (1519 / 342) generated maps with re-judged new rows and clean `--diff`, running only the literal I19a Verify tests; I19b refreshed write-transaction (434 / 44), tx-submit (249 / 44) and host (1520 / 344) generated maps with re-judged new rows and clean `--diff`, running only the literal I19b Verify tests; I20a deleted the disabled v1 TTY confirmation executable task/source and Host confirm_write runner branch, kept non-executable historical validation, and refreshed terminal (527 / 79), write-transaction (434 / 44) and host (1520 / 344) maps with re-judged new test rows and clean `--diff`, running only the literal I20a Verify tests; I20b deleted the legacy public `ExecutionTask`/`write_execution_flow` entry and `write_task` execution methods, kept crate-private test-only historical input validation, removed the unused `TerminalIo::is_interactive` capability, and refreshed write-transaction (407 / 46) and terminal (527 / 79) maps with re-judged new doctest rows and clean `--diff`, running only the literal I20b Verify tests. I20c deleted the old v1 preview/report projection entries and production render path, withdrew the `ProjectWriteOutputTask` descriptor, kept the original text/JSON vector assertions in crate-private test-only historical pure render rules, and refreshed terminal (527 / 81) and task-contract (0 / 27) maps with re-judged new doctest/unit rows and clean `--diff`, running only the literal I20c Verify tests; I20d deleted the legacy v1 HostTasks/RealTaskRunner empty pass-through entries and duplicate freeze_target forwarding override, folded the historical execution module into `write_task::historical`, removed the terminal root historical re-export and unused Host `sha3`/write-transaction `task-contract` Cargo edges, tightened structural assertions, and refreshed write-transaction (407 / 46), terminal (527 / 81) and host (1520 / 344) maps with clean `--diff`, running only the literal I20d Verify tests; I21a moved v1 sign frame codec/request binding/reply validation to the four signer-client operations, removed the bare prepare helper and descriptor/SignerClientPort forwarding routes, and refreshed signer-client (90 / 22), host (1512 / 344), host/signer (453 / 26) and task-contract (0 / 27) maps with re-judged new rows and clean `--diff`, running only the literal I21a Verify tests; I21b moved the v2 sign frame codec, slot/expected-identity/capability binding and reply validation into four signer-client operations, made the Signer Host formally depend on the control-free signer-client sign codec while keeping control local, removed duplicate Host identity/slot mapping and Signer Host v2 wire/kind codec, and refreshed signer-client (170 / 24), host/signer (447 / 26) and host (1512 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I21b Verify tests. I22a added the closed Signer Host `serve_flow`/`SignerServeSession` startup and reverse-order service resource stack, moved openssl-signer startup Probe/Harden/InspectKey into single task operations, added pure write-transaction signature authorization operations, and refreshed host/signer (447 / 26), openssl-signer (205 / 19) and write-transaction (451 / 47) maps with re-judged new rows and clean `--diff`, running only the literal I22a Verify tests. I22b added the closed Signer Host `unlock_flow`/`UnlockTask` unlock operation machine and openssl-signer protected-input `request_unlock_flow`/`RequestUnlockTask`, closed the openssl-signer `unlock_primary_flow`/`UnlockPrimaryTask` and `unlock_secondary_flow`/`UnlockSecondaryTask` provider operations, removed the duplicate unlock/control entries and recomputed lock-state/identity paths, and refreshed host/signer (453 / 26) and openssl-signer (225 / 21) maps with re-judged new rows and clean `--diff`, running only the literal I22b Verify tests. I22c added the closed Signer Host `lock_flow`/`LockTask` lock operation machine and openssl-signer `destroy_key_flow`/`DestroyKeyTask` cached key destruction operation, removed the duplicate engine lock entries and `lock_slot_command`, and refreshed host/signer (468 / 26) and openssl-signer (228 / 21) maps with re-judged new rows and clean `--diff`, running only the literal I22c Verify tests. I22d added the closed Signer Host `status_flow`/`StatusTask` status query operation machine and single `status_command` entry, removed the legacy v1 status control response variant, recomputed engine lock-state getters and duplicate status command/response paths, and refreshed host/signer (479 / 26) plus affected host/openssl maps with re-judged new rows and clean `--diff`, running only the literal I22d Verify tests. I22e added the four closed Signer Host sign operations (v1/v2 GetIdentity/SignMessage) consuming write-transaction `MatchIdentityTask`/`AuthorizeSignatureTask` and one openssl-signer provider call, closed openssl-signer `sign_message_flow`/`SignMessageTask` and `sign_digest_flow`/`SignDigestTask`, removed old raw engine sign/identity entries and raw key signing methods/bare functions, added private signer-client one-exchange flows without public surface change, and refreshed host/signer (519 / 26), openssl-signer (240 / 23) and signer-client (184 / 24) maps with clean `--diff`, running only the literal I22e Verify tests. I23a added the closed Signer Host `allocate_event_flow`/`AllocateEventTask` event-allocation operation and openssl-signer `generate_event_key_flow`/`GenerateEventKeyTask` and `generate_handle_flow`/`GenerateHandleTask` provider operations, withdrew the old public engine allocation entry/bare provider helpers/public key-object methods, added signer-client private `allocate_event_account_flow`, removed duplicate CLI event-capability state copy/revalidation while keeping the single plan-owned allocation, and refreshed host/signer (527 / 27), openssl-signer (252 / 26), signer-client (185 / 24) and host (1512 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I23a Verify tests. I23b added the closed Signer Host `sign_event_flow`/`SignEventTask` event-signing operation consuming write-transaction `AuthorizeEventUseTask` and the closed openssl-signer `sign_event_flow`/`SignEventTask` provider operation, withdrew the old public `SignerEngine::sign_event_account` and bare `sign_event_account_message` helper, added signer-client private `sign_event_account_flow` without retry/re-sign, removed duplicate CLI event-sign reply binding revalidation while keeping the single plan-owned allocation, and refreshed host/signer (543 / 27), openssl-signer (258 / 27), signer-client (186 / 24) and host (1511 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I23b Verify tests. I23c added the closed Signer Host `retire_event_flow`/`RetireEventTask` event-retirement operation owning explicit protocol retirement, fixed-TTL expiry cleanup and service-end wipe with original wipe/audit order, withdrew the old public `SignerEngine::retire_event_account`/`tick_event_accounts`/`wipe_event_accounts_for_process_end` entries, added signer-client private `retire_event_account_flow`, kept no CLI capability state copy and no rent reclaim, and refreshed host/signer (557 / 27), signer-client (187 / 24) and host (1511 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I23c Verify tests. I24a added the component `list_routes_flow`/`ListRoutesTask` route-permission owner, removed cctp `CctpRouteOutcome`/`CctpProtocolTask::route`/`constants::route_result`/quote route stage and data route-construction allowlist policy, withdrew the four bare bridge policy validation root re-exports (Host drives ListRoutes and `BridgePolicySession::decide`; terminal keeps the same-chain/cross-family syntax gate), and refreshed data/shared (938 / 100), bridge-transfer (457 / 19), cctp (370 / 25), terminal (528 / 81), evm (601 / 49) and host (1515 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I24a Verify tests. I24b added the component `check_protocol_amount_flow`/`CheckProtocolAmountTask` amount/fee-bound owner, removed cctp `CctpAmountOutcome`/`check_amount`/quote bound policy and error codes, removed data quote/record/preview construction bounds policy and Host duplicate fee-bound checks, and refreshed data/shared (928 / 100), bridge-transfer (500 / 20), cctp (339 / 25), terminal (528 / 81) and host (1521 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I24b Verify tests. I24c added the component `quote_transfer_flow`/`QuoteTransferTask` Terms→Costs quote/cost-policy owner, withdrew `CheckProtocolAmountInput::Quote` and Host `cctp_error`, narrowed cctp `CctpQuoteTask::quote` to protocol fee terms only and removed `CctpQuoteResultClass`/quote-policy error codes and Fast-allowance/acceptance policy, and refreshed bridge-transfer (534 / 21), cctp (308 / 25) and host (1498 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I24c Verify tests; I24d added the component `prepare_transfer_flow`/`PrepareTransferTask` precondition/prepare owner, withdrew the old `BridgePolicySession`/`BridgePrecheckRequest`/`bridge_policy_flow` gate and bare validation helpers, routed Host prepare only through the owner, and refreshed bridge-transfer (529 / 21) and host (1511 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I24d Verify tests; I25a added the evm `read_allowance_flow`/`ReadAllowanceTask` and `decide_approval_flow`/`DecideApprovalTask` operations, withdrew the bare `classify_allowance`/`decode_allowance_result` exports and Host allowance re-judgement, and refreshed evm (638 / 49) and host (1522 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25a Verify tests; I25b added the evm VerifyNetwork/ReadNonce/ReadFeeQuote/EstimateGas operations, consolidated base-fee/total-fee judgement in nonce_gas.rs, removed duplicate fee judgement and hand-guessed defaults, withdrew the old EvmTask methods and from_gas_price/EvmFeeBound::from_quote, and refreshed evm (705 / 49) and host (1539 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25b Verify tests; I25c added the evm ValidateAsset/ValidateSpender/BuildApproval/BuildBurn/BuildReceive/ValidateCall/DecodeAbiBytes operations, withdrew the bare selector/build/validator exports and Host `decode_abi_bytes` with typed Host operation routing, and refreshed evm (789 / 50) and host (1529 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25c Verify tests; I25d added the evm EncodeTransaction/DecodeTransaction/VerifyAndFreeze operations, withdrew the bare transaction codec/validation exports and `EvmTransaction` constructors with Host encode routing only through the typed operations, and refreshed evm (858 / 50) and host (1530 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25d Verify tests; I25e added the evm ExtractDeposit/ExtractBurn/ExtractReceive/ExtractBurnCandidates/ExtractApproval/ParseReceipt/ReadReceipt operations, withdrew the bare receipt/event exports and `EvmTask::transaction_receipt`, removed Host manual receipt/event/approval log parsing, and refreshed evm (952 / 50) and host (1522 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25e Verify tests; I25f added the evm VerifySignature local signature/signer-role operation, withdrew Host handwritten secp256k1 verification and routed Host local verification/freeze only through evm operations, and refreshed evm (966 / 51) and host (1485 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I25f Verify tests. Run the skill script with `--diff`, judge only affected rows, then `--write --prune` and re-check `--diff` (do not hand-edit generated study blocks). Current refreshed counts: terminal 528 branch rows / 81 test rows, host 1474 / 344, solana-cctp 338 / 31, host/signer 557 / 27, openssl-signer 258 / 27, signer-client 187 / 24, wallet-binding 162 / 40, task-contract 0 / 27, store 651 / 81, rpc 505 / 73, klend 275 / 123, scope 44 / 14, evm 966 / 51, cctp 308 / 25, tx-submit 249 / 44, portfolio 80 / 38, metrics 143 / 71, solana-tx 133 / 37, data/shared 928 / 100, bridge-transfer 529 / 21, write-transaction 451 / 47, positions-query 155 / 43, position-reconcile 83 / 37. I26a added the closed solana-cctp `resolve_recipient_flow`/`ResolveRecipientTask` operation, deleted Host manual ATA derivation/parsing and duplicate ATA checks, and refreshed solana-cctp (294 branch rows / 29 test rows) and host (1477 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I26a Verify tests; I26b added the closed solana-cctp ExtractSent/ExtractReceived/CheckEventAccount/MatchEventTemplate operations with fixed program/event-position ownership, removed Host duplicate template checking and manual instruction scanning, and refreshed solana-cctp (320 / 31) and host (1470 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I26b Verify tests; solana-cctp is no longer stale. I26c added the closed solana-cctp `assess_fees_flow`/`AssessFeesTask` operation owning Solana fee/rent account sizes and the explicit fee/rent check (with missing-account refusal, insufficient fee/rent and unknown-not-zero preserved), removed Host duplicate rent-estimate/account-size judgement and the old bare `SolanaCctpTask::assess_fees` entry, and refreshed solana-cctp (338 / 31) and host (1474 / 344) maps with re-judged new rows and clean `--diff`, running only the literal I26c Verify tests.

## Design history in `plans/`

`plans/` contains historical requirements, architecture, task, amendment, and acceptance records for past work. It is read-only design history for traceability, not current user instructions. Do not rewrite old plans to match later wording; when recording new work, follow the existing plan directory conventions and update `plans/README.md`.

## Pull request flow

1. Create a focused branch from the latest `main`.
2. Make small, behaviour-scoped changes with tests and matching documentation updates.
3. Run the checks in [CONTRIBUTING.md](../CONTRIBUTING.md): `fmt`, `check`, `clippy`, `test`, `doc` tests, and `python3 scripts/validate-agent-plugin.py`.
4. Confirm no secret keys, seed phrases, passphrases, real key files, credentials, or build artifacts are staged.
5. Open a pull request with the repository template, stating what changed, what was verified, and any remaining limitations.
6. Report security issues privately per [SECURITY.md](../SECURITY.md), never in a public pull request or issue.
