# Contributing

Thank you for your interest in improving Uniclaviger. This repository contains the `uniclaviger` / `uniclaviger-signer` Rust workspace, six Agent Skills, and the Agent Plugins 1.0.0 package metadata.

## Development setup

Prerequisites:

- Rust stable with Rust 2024 edition support (`rustc >= 1.85`) and Cargo.
- `rustfmt` and Clippy components (`rustup component add rustfmt clippy`).
- `git`.
- For `uniclaviger-signer`: a C toolchain, `pkg-config`, and OpenSSL 1.1.1 or newer development files with Ed25519 support. `uniclaviger` itself does not link OpenSSL.
- Python 3 for `scripts/validate-agent-plugin.py`.

Clone the repository and work on a branch:

```sh
git clone https://github.com/Uniterra-Solutions/uniclaviger.git
cd uniclaviger
```

No CI service is configured for this repository; run the checks locally before opening a pull request.

## Required checks

Run from the repository root:

```sh
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked
cargo test --locked --workspace --all-targets
cargo test --locked --workspace --doc
python3 scripts/validate-agent-plugin.py
```

- Default tests are fully offline: they use fake signer servers, scripted RPC transports, and synthetic or captured public fixtures. They do not read real keys, do not connect to the network, and do not touch an OS keychain.
- The three mainnet smoke tests in `crates/host/cli/tests/mainnet_smoke.rs` are `#[ignore]` and run only with explicit `UNICLAVIGER_RUN_MAINNET_SMOKE=1`. They are manual observation tools only and are not part of CI; before release run the read-only Solana bridge burn simulate-only smoke once and record the observation. See [docs/cli.md](docs/cli.md#tests-and-manual-mainnet-smoke).
- Plugin and skill validation checks the Agent Plugins 1.0.0 manifest, runtime marketplaces, skill frontmatter/content, and installer scripts. See [docs/agent-plugin.md](docs/agent-plugin.md).

## Documentation changes

- Write new and edited public documentation in clear English.
- Keep technical identifiers, command names, flags, JSON fields, error codes, links, and mermaid structures accurate. Do not invent features or unverified results.
- Update the documentation index at [docs/README.md](docs/README.md) when adding or moving a guide, and fix relative links in the same change.
- Cross-link related guides instead of duplicating large sections.
- Keep internal governance jargon (approval meeting notes, internal decision IDs) out of public-facing docs; describe public behaviour rules and honest limitations instead.
- `plans/` is design and planning history. Do not rewrite old plans to match current wording; add or update design notes only when recording new work.
- `AGENTS.md` files are repository agent instructions and knowledge-base tables. If code changes behaviour, update the affected crate `AGENTS.md` branch rows per the knowledge-base skill workflow instead of editing generated tables by hand.

## Pull request expectations

- Keep changes small and focused; split unrelated work into separate pull requests.
- Add or update tests for behaviour changes and keep the existing boundary and docs-consistency tests passing.
- Do not include secret keys, seed phrases, passphrases, real key files, `.env` files, or credentials anywhere in the tree, commit history, fixtures, logs, or examples. Use placeholders and runtime-generated test keys only.
- Do not commit build artifacts or generated output (`target/`, `.DS_Store`, local sockets, preview records, or vendored build output). `vendor/` is a deliberate read-only snapshot and is excluded from the workspace.
- Keep the lockfile consistent; do not bypass `--locked` in project checks.
- Describe user-visible behaviour, verification commands run, and any remaining limitations in the pull request body. Use the pull request template.
- By contributing, you agree that your contributions are licensed under the repository's [MIT License](LICENSE) and that you will follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Security reports

Do not open a public issue for vulnerabilities involving signing, key handling, socket isolation, or transaction authorization. Follow [SECURITY.md](SECURITY.md) and report privately through GitHub Security Advisories.

## Questions and conduct

Use GitHub issues for non-security bug reports and feature requests; see `.github/ISSUE_TEMPLATE/`. Be respectful and follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
