# Kamino Agent Plugin | KLend position-management requirements (2026-12-25)

Proposed by the Director of Product Planning and compiled into the plan package by the coordinator. Chairman's original request:

> Add support to kamino agent plugin for basic position-management operations such as withdrawing and depositing user collateral, repaying debt, and extra borrowing. Break tasks small, implement the related CLI tools incrementally, then have the coordinator complete testing. Must have simulate-only mode, and transactions default to simulate, defaulting to public RPC.

## 1 Problem, purpose, and scenarios

After finding a KLend obligation in some market, the holder needs to add collateral, withdraw available assets, reduce debt, or borrow more, first knowing how wallet cash flows, debt, fees, and liquidation risk change. CLI users and JSON-reading tools should be able to calculate against a public address and get on-chain program simulation results. Only the authorized holder may confirm execution through an independent signer. Successful simulation does not guarantee future fill.

## 2 Baseline and scope

Baseline main `c9de91a`. `plans/20261217T1514Z-wallet-positions` and `plans/20261218T1359Z-live-rpc-portfolio` are approved; `plans/20261218T1825Z-withdraw-stake-transactions` is still draft but already implemented. This extends its previously excluded borrow/repay scope while retaining approved read-only query and binding behavior.

- **Keep** `deposit-collateral --liquidity-base-units N`: deposit collateral from holder SPL underlying; preserves atomic Vanilla obligation and required UserMetadata creation when no position exists.
- **Keep** `withdraw-collateral (--collateral-base-units N | --all)`: withdraw underlying by cToken base units. `--all` is limited to that reserve of that obligation, not maximum safe withdrawable amount.
- **Add** `repay --liquidity-base-units N`: repay existing debt of specified reserve from holder's same-mint funds. N is maximum debit this time, calculated at execution time by debt and protocol rounding; preview lists actual debit and estimated remaining debt. Refuse over currently repayable amount, never auto-change amount. Display result on exact payoff, no guarantee against future interest dust.
- **Add** `borrow --liquidity-base-units N`: borrow specified asset on holder's existing collateralized obligation, either first borrow of that reserve or additional existing borrow. N is net amount wallet should receive; separately list protocol fee and new total debt; reject if cannot achieve exactly. Receipt limited to holder's matching ATA; account creation rent must be disclosed.
- All four use `kamino-agent`, `--market`, `--reserve`, optional `--obligation`, `--wallet`, `--json`. Single market, single position, single target reserve, single operation per call.
- **Exclude**: general reserve deposit/redeem, withdrawing by underlying amount, Vault/Earn, Multiply, Farms, liquidity pools, swap, batch, repay on behalf, arbitrary recipient, borrow auto position creation, max borrow, repay `--all`, automated strategies, and new Agent Skills.

## 3 Priorities and incremental delivery

P0 delivers individually acceptable CLI increments in order:

1. Seal unauthorized send paths; fix modes, RPC, output, and test doubles.
2. Wire deposit unsigned simulation and verify RPC packets.
3. Wire withdraw and `--all` regression.
4. Implement fixed-amount repay and failure cases.
5. Implement fixed-amount borrow, fees, and risk checks.
6. Connect the four to shared confirmation, re-simulation, signing, submission, and result tracking; verify in isolated environment.
7. Coordinator independently reruns R1–R16, recording version, input, expected, actual, pass/fail item by item.

Each step delivers corresponding tests first. P1 candidate: full repay with debit cap, decided separately.

## 4 Mode and RPC contracts

Current contradiction: README, CLI main, host/write, and docs/signing disagree on whether P0 mainnet is writable; cannot assume current code blocks mainnet.

- No mode flag is fully equivalent to `--simulate-only`. Explicitly running the four commands connects to RPC to read, build transaction, simulate, output preview and result, then exit. TTY never asks to sign; works without signer. Simulation-only still submits public address and transaction intent to RPC; help must explain.
- Only send syntax: rerun with original parameters plus both `--execute --confirm-digest <64 hex>`. Providing only one, mixing with `--simulate-only`, legacy TTY confirmation, or `--yes` must not send. No implicit env/stdin authorization. No skip-simulation switch.
- RPC precedence: `--rpc-url` > `KAMINO_RPC_URL` > `https://api.mainnet-beta.solana.com`. Trim each layer, skip blank, first non-blank invalid errors. Default `mainnet-beta`, other networks rejected. Account/quotes on-chain reads, simulation, fee, submit, status lookup share the same selected RPC, never silently switch. Portfolio/Metrics URLs query-only. Default test environment remains offline.
- Mainnet write threshold see D1.

## 5 Limits and non-functional requirements

- CLI reads only `--wallet` or local read-only binding. Execution obtains public identity and signs exact message only through Unix sign socket, `--signer-socket` over `KAMINO_SIGNER_SOCKET`; verifies locally, never reads secret key, passphrase, keychain, or control socket. Output and logs must not leak keys, RPC credentials, or complete signed transactions.
- Explicit N limited to decimal integer 1 to 18446744073709551614. Arithmetic per mint decimals and protocol fixed-point rules; forbid floats, truncated input, or overflow. JSON amounts and ratios are exact strings. Risk judged by complete position, valid prices, interest, reserve limits, and protocol rules. Stop with actionable reason on insufficient data, unsupported instruction needed, over limit, or unverifiable.
- New digest binds operation, network, wallet and expected signer, market, obligation/creation plan, reserve, mint, unit and amount, payment/receipt accounts, quote and risk bounds, fee caps, account creation and rent, policy version, and original deadline. Execution must reload original preview and recompute/compare; arbitrary input digest alone does not pass. Keep network fee cap 5,000 and rent cap 10,000,000 lamports; protocol borrow fee listed separately. Blockhash may update, but new message must be re-simulated.

## 6 Acceptance conditions

Each entry lists precondition/input, action, expectation, and check method in order; any mismatch fails. Successful execution cases use isolated test authorization, fake RPC, and test signer. Rejections before signing must verify zero signature and zero submit.

- **R1** | Provide differing `--wallet` and binding, or binding only, for target selection on four commands. Explicit address takes precedence without changing binding. Single complete scan row reused, multiple require explicit, missing address, incomplete data, wrong owner/market/reserve rejected. Compare target and store before/after with fixtures.
- **R2** | Deposit N on positioned and zero-position samples; verify sufficient source balance, cToken floor, reverse-calculated actual debit ceil not over N, only zero-position without specified target may create Vanilla. Verify account creation, rent, credited amount with rounding, PDA vectors, decoded instructions. Zero output or insufficient balance rejected.
- **R3** | Withdraw partial and `--all` on positioned samples; verify cToken reduction, floor underlying credited, final no-debt full-withdraw close warning. No position, over-withdraw, insufficient liquidity, or unhealthy after withdrawal rejected. Compare quote, instructions, error codes.
- **R4** | On interest-free integer samples with debt 100, repay 40 or 100 should debit 40/100, remaining debt 60/0. Also test interest dust, no debt, wrong mint, repay 101, insufficient balance. Independently verify dust and rejection reasons, confirm no extra borrow or position-creation instructions.
- **R5** | Borrow N with sufficient collateral and target debt zero/non-zero; verify holder ATA net increase N, total debt increase N plus protocol fee, preview lists before/after debt and LTV. Compare instructions and quote with non-zero rate vectors. No position, no collateral, over limit, insufficient liquidity, or risk limit violation rejected.
- **R6** | Input 1, valid number above 2^53, allowed upper bound; verify parsing and JSON lossless; also test missing amount, 0, negative, decimal, exponent, u64::MAX, overflow, wrong unit, or mutually exclusive flags all rejected. Parser tests separate numeric validity from fund sufficiency.
- **R7** | Run all four valid cases in default and `--simulate-only`, covering TTY, pipe, JSON, nonexistent signer socket. Must report simulated, submitted false, no transaction signature, exit 0. Call records verify `simulateTransaction` present, no signer connection, no confirmation prompt, no submit or status query.
- **R8** | Incomplete explicit confirmation params, mixed modes, `--yes`, or skip-simulation flags exit 2 at parse. Mainnet unauthorized build even with complete params, changed RPC, or configured signer still refuses execution exit 1. Verify with CLI matrix and double counts.
- **R9** | Combine flags, env, whitespace, defaults, invalid URL, 429, timeout, unsupported network on four commands. Intercepted transport verifies §4 precedence, single endpoint throughout, errors no fallback, no real network. Also verify query and local binding original behavior.
- **R10** | Capture simulation request, independently decode base64 to complete Solana transaction with correct signature placeholders, verify v0 message, blockhash, confirmed, sigVerify=false, replaceRecentBlockhash=false. Message-only fails. Inject program error, missing response fields, or timeout must exit non-zero without executable confirmation. Verify by packet decode and spy.
- **R11** | After successful simulation rerun across processes; modify binding fields, change digest, or advance fake clock to original preview full 300 seconds → reject and require new preview. Unexpired consistent control may continue. Verify with fixed clock, quote, digest vectors.
- **R12** | Given valid confirmation, re-read state and re-simulate. Call sequence verifies signer identity match, current simulation success, fees within cap before signing once, signed message byte-identical to simulation, local verification passes before submit. Inject wrong public key, locked, fee unknown/over cap, simulation failure, or wrong signature → no submit.
- **R13** | Inject pre-sign and post-sign blockhash expiry, submit timeout, resend, confirmation responses. Pre-sign update must re-simulate; post-sign must not re-sign or switch transaction, at most two same-bytes resends. Only confirmed/finalized without on-chain error counts filled; unknown must retain queryable signature and prompt status check first. Decide via RPC trace, signature count, exit code.
- **R14** | Inject stale, emergency shutdown, missing price, unsupported farm, transaction size exceeded, or unsafe-to-compute cases. Check each operation rejects explicitly per applicable limit, cannot skip required refresh, silently split, or switch position. Compare error codes and instructions with negative fixtures.
- **R15** | Output text and JSON for same success, refusal, simulation failure, confirmed, unknown cases. Compare version, mode, status, target, unit, payment/receipt and fees, risk, warnings, digest/expiry when usable, error, next step. Simulation success or confirmed exit 0, business failure or unknown 1, syntax errors stderr exit 2. Verify with snapshots and sensitive string scan. Existing `tx-preview/v1` has no status; new semantics need explicit versioning and migration example.
- **R16** | Coordinator reruns default tests and four-command integration matrix in environment without external network, real keys, or keychain; verify all pass and external connections/real signing/sending are zero. Reuse `fixtures/klend/collateral`, `fixtures/rpc`, `fixtures/transactions`, `crates/host/cli/tests/write_acceptance.rs`, `write_wiring.rs`; add borrow/repay vectors. Mainnet smoke only manual `KAMINO_RUN_MAINNET_SMOKE=1` with explicitly selected ignored tests, unsigned simulation only. Early refusal recorded as incomplete simulation; mainnet observation does not block release.

## 7 Pending decisions (D1–D4, owner: chairman)

- **D1 | Real mainnet writes**: A) first seal and accept full flow offline, open after approval (product office recommends); B) open four explicit `--execute` real mainnet writes, but only when `--execute --confirm-digest` valid. Coordinator recommends **B** per chairman's "transactions default with simulate" (default simulate, explicit real send). If A, delivery says "mainnet simulation only" and cannot claim actual position adjustment.
- **D2 | Send syntax**: switch to explicit `--execute --confirm-digest` (coordinator/product recommends), or keep legacy TTY/single digest send. Cost: old scripts migrate, old digest invalid. Recommend **A**.
- **D3 | First borrow of new reserve**: allow existing collateralized obligation to first borrow specified reserve, or limit to existing same-reserve debt. Recommend **A** (same risk checks for first/additional borrow).
- **D4 | Repay scope**: this phase fixed-amount repay (recommended), or also support `--all` with max debit cap. If must full settle once, add interest change, debit cap, settlement acceptance. Recommend **A**.

**2026-12-25 chairman approval**: all finalized per recommendations — D1 B (mainnet explicit `--execute --confirm-digest` real send, default simulate only), D2 A (remove legacy TTY/single digest send path, old digest invalid), D3 A (existing collateralized obligation may first borrow new reserve), D4 A (this phase fixed-amount repay, no repay `--all`).

## 8 Amendment: explicit stale refresh and KLend V2 Farm sync (R17–R19, 2026-12-26)

Chairman approved extending stale/Farm scope on item 329, making the knowledge base established only after original wallet mainnet unsigned simulation succeeds; adopts recommendation: original withdraw 1000 preferred, also allow original target deposit 100, first version supports only existing-position Scope simulation-only path, allows refreshing explicit stale obligation and single-segment Scope reserve, supports existing valid delegated collateral Farm UserState and V2 auto-sync, reject configured target debt farm first, first version no Init. Original R1–R16 unchanged; R14 refined to "only proven refreshable with complete necessary Farm evidence may simulate, others rejected".

- **R17 | All-position refresh.** Enumerate 8 combinations of stale bits for obligation, target, non-target on fixed two-reserve position. When other fields valid and only flags differ, refresh result must be identical. Use coordinator supplemental capture (three stale bits 111, USDC same-slot price_status=0, cbBTC cross-slot price_status=63) with current-round new prices, compare against T29's 100. Changing old price to other non-zero or emptying old flags must not change result. Deleting any new price, same-slot None with old full flags, tampering non-target TWAP, future Clock relation, non-boolean stale, skipping any refresh, or leaking unrefreshed risk value must be detected. New positions, non-Scope, legacy keep original rejection for this extension input.
- **R18 | Farm pairing and readback.** Verify with coordinator's 24 supplemental entries, corresponding projection verifies USDC UserState exists and is staked, deposit/withdraw has neither Init nor Farm rent. Verify original withdraw 1000 and separate deposit 100 stake, totals, and ATA diff; reject wrong side, wrong PDA, swapped program marks, missing User, wrong diff, and fake success with only err=null. Borrow/repay target without debt farm keeps two placeholders.
- **R19 | Real mainnet milestone.** Keep original four cases; preferred original `withdraw-collateral --collateral-base-units 1000`, also allow same wallet/market/position/USDC target `deposit-collateral --liquidity-base-units 100` as substitute (both tiny amounts; coordinator mainnet observation uses small amounts first). At least one original-position deposit/withdraw actually reads and verifies this pair of configured Farm accounts, succeeds through official path unsigned simulation (exit 0 simulated, submitted=false, zero sign/send, no preview, no confirmation credentials), confirms deposit/withdraw diff, then unlocks item 310 knowledge base. On real machine three stale flags recorded truthfully per current B, do not demand market reproduce 111; if real machine naturally fresh, record that fact, historical stale path proven offline. Cannot substitute with borrow, refresh-only, early refusal, offline success, or read-only capture; other original cases judged per real-machine conditions item by item, rate limits etc. insufficient to prove business rejection.
