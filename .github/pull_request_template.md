## Summary

Describe the behaviour change and why it is needed.

## Changes

- 

## Verification

List the commands you ran and their results:

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo check --workspace --locked`
- [ ] `cargo clippy --workspace --all-targets --locked`
- [ ] `cargo test --locked --workspace --all-targets`
- [ ] `cargo test --locked --workspace --doc`
- [ ] `python3 scripts/validate-agent-plugin.py`

## Checklist

- [ ] No secret keys, seed phrases, passphrases, real key files, credentials, or generated build artifacts are included.
- [ ] Runtime/CLI behaviour is unchanged unless described above and covered by tests.
- [ ] Documentation is updated in English, relative links are valid, and `docs/README.md` is updated if guides were added or moved.
- [ ] Scope/Farm `SimulationOnly`, simulate-first defaults, confirmation digest/TTL, and signer boundary behaviour remain intact, or the change is described explicitly.
