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
- Knowledge-base state after I11: root `AGENTS.md` and `docs/knowledge-base-index.md` include the 24-crate map and bridge contracts. The generated per-crate branch tables for the new/modified bridge crates (`crates/components/bridge-transfer`, `crates/plugins/solana-cctp`, `crates/plugins/signer-client`, `crates/plugins/openssl-signer`) are stale pending a full manage-repo-knowledge-base pass (after I04d `crates/host/signer` and `crates/host/cli` are refreshed and after I05a `crates/components/wallet-binding` and `crates/components/task-contract` after I05d/I05e `crates/components/wallet-binding`, after I06a/I06b/I06c `crates/plugins/store`/`crates/plugins/terminal`, after I07 `crates/data/shared`/`crates/plugins/store`/`crates/plugins/metrics`/`crates/plugins/portfolio`/`crates/components/positions-query`/`crates/components/position-reconcile`/`crates/components/task-contract`/`crates/host/cli`, and after I08a/I08b/I08c/I08d/I08e/I09a/I09b/I09c/I09d/I09e/I09f/I10a/I10b/I10c/I10d/I11a/I11b/I11c/I11d/I11e `crates/components/positions-query`/`crates/components/task-contract`/`crates/host/cli`/`crates/plugins/portfolio`/`crates/plugins/metrics`/`crates/plugins/rpc`/`crates/plugins/klend` are refreshed; see below); run the skill script with `--diff`, judge only affected rows, then `--write --prune` and re-check `--diff` (do not hand-edit generated study blocks). Under I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d and I11e the `crates/plugins/terminal`, `crates/host/cli`, `crates/host/signer`, `crates/components/wallet-binding`, `crates/components/task-contract`, `crates/plugins/store`, `crates/plugins/rpc`, `crates/plugins/evm`, `crates/plugins/cctp`, `crates/plugins/tx-submit`, `crates/plugins/portfolio`, `crates/plugins/metrics`, `crates/data/shared`, `crates/components/positions-query` and `crates/components/position-reconcile` study blocks were refreshed with `branch_map_rust.py --diff/--write` and the final `--diff` reports no added, changed, removed, or pending rows (terminal 517 branch rows / 78 test rows, host 1462 branch rows / 339 test rows, host/signer 453 branch rows / 26 test rows, wallet-binding 162 branch rows / 40 test rows, task-contract 0 branch rows / 27 test rows, store 530 branch rows / 81 test rows, rpc 505 branch rows / 73 test rows, klend 100 branch rows / 123 test rows, evm 602 branch rows / 49 test rows, cctp 374 branch rows / 25 test rows, tx-submit 129 branch rows / 34 test rows, portfolio 80 branch rows / 38 test rows, metrics 143 branch rows / 71 test rows, data/shared 916 branch rows / 100 test rows, positions-query 112 branch rows / 42 test rows, position-reconcile 81 branch rows / 37 test rows).

## Design history in `plans/`

`plans/` contains historical requirements, architecture, task, amendment, and acceptance records for past work. It is read-only design history for traceability, not current user instructions. Do not rewrite old plans to match later wording; when recording new work, follow the existing plan directory conventions and update `plans/README.md`.

## Pull request flow

1. Create a focused branch from the latest `main`.
2. Make small, behaviour-scoped changes with tests and matching documentation updates.
3. Run the checks in [CONTRIBUTING.md](../CONTRIBUTING.md): `fmt`, `check`, `clippy`, `test`, `doc` tests, and `python3 scripts/validate-agent-plugin.py`.
4. Confirm no secret keys, seed phrases, passphrases, real key files, credentials, or build artifacts are staged.
5. Open a pull request with the repository template, stating what changed, what was verified, and any remaining limitations.
6. Report security issues privately per [SECURITY.md](../SECURITY.md), never in a public pull request or issue.
