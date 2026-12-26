# Engineering tasks and incremental CLI acceptance

Path abbreviations and contracts are in [architecture.md](architecture.md). The following is a plan, not yet dispatched work. Each T has one worker and one PR; the PR author owns it until mergeable. The Director independently completes final acceptance. `Files` is the only writable scope; expand braces item by item and treat non-existent files as proposed additions. Shared fixtures may be read but not modified in another owner's files. Each item delivers counterexamples first, then passing evidence; new Verify targets are supplied by each PR and must actually execute non-zero tests. All commands run from the repository root; the offline cache must be prepared in advance.

**Merge and acceptance order.** First T01 locks the old path, then T02–T05 freeze declarations and offline doubles. T06–T12 can proceed in parallel where dependencies allow, and T13–T16 each complete one operation. T17 is the only short wiring PR responsible for Rust module registration; submit it as five buildable commits C0, C1, C2, C3, C4, accepting the CLI step by step and never squashing it into a single release. Each operation PR first compiles the same private modules in K's dedicated test target; T17 only wires in tested sources. T18 confirms signing and sending, T19 covers documentation and manual observation, and T20 is Director acceptance. If a prior CLI step fails, stop enabling the next step. Unwired operations explicitly reject instead of returning simulated success. Test authorization exists only in isolated test assembly; the official unapproved build has no runtime release switch.

### T01 Close the legacy CLI and Host send path (R7, R8, R12, R13)
- Contract: yes
- Contract outputs/inputs: legacy WriteHostRequest → rejection result that cannot obtain signing/sending effects. Keep existing request/outcome shapes and provide reusable failure and ordering cases.
- Depends on: none
- Files: H/src/host/write.rs, H/tests/{write_acceptance,write_wiring,legacy_write_lock}.rs
- Done when: the legacy run_write is closed before reading signer, prompting, or RPC, and the reachable legacy run_execution is removed. TTY, single digest, direct call, or URL override cannot authorize it. Legacy command binary success cases must not keep using the real entry to test no-signer rejection, to avoid outbound calls once T17 enables simulation. Legacy "must sign" and "no signer must reject preview" cases become old-path rejection and reusable offline vectors; retain query zero-write assertions, and move each later positive and error trace to T13–T18. Tests must not claim simulated success merely because rejection returned early.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test legacy_write_lock --test write_acceptance --test write_wiring`

### T02 Freeze v2 data, enums, and compilation inputs (R2–R6, R10–R15)
- Contract: yes
- Contract outputs/inputs: PositionRequest, Action, Mode, Snapshot, Plan, Quote, Risk, Receipt, Record, Error, Report. Add two InstructionKind variants and S private shared compilation inputs.
- Depends on: T01
- Files: D/src/{lib,write,position}.rs, D/tests/position_data.rs, S/src/compile.rs, Cargo.toml, Cargo.lock, H/Cargo.toml, F/Cargo.toml, U/Cargo.toml
- Done when: cross-boundary value domains, fields, optionality, and versions are frozen at once; private construction rejects zero, MAX, wrong units, and illegal states. Retain legacy WriteOperation::ALL and tx-output/v1. Keep S exhaustive match and enum synchronized; accept only the fixed KLend program. Register URL parsing, nonce, and safe file dependencies here only when actually needed, update the lockfile, and verify the CLI does not link OpenSSL.
- Verify: `cargo test --locked --offline -p kamino-agent-data -p kamino-agent-plugin-solana-tx`, `cargo check --locked --offline --workspace --all-targets`

### T03 Declare tasks and write authority; complete boundary checks (R1, R7, R8, R11–R13, R16)
- Contract: yes
- Contract outputs/inputs: T02 data → I/O and authority for planner, simulation, preview access, confirmation, signing/sending, tracking, and projection.
- Depends on: T02
- Files: A/src/contracts.rs, A/tests/{contracts,public_surface,position_contracts}.rs, H/tests/boundaries.rs
- Done when: task-contract still contains only contract declarations. Verify StoreBindingTask is the only HostExclusiveSharedWrite and PreviewStoreTask is the only HostExclusivePreviewWrite. Only the designated Sign/Submit are allowed. Check normal dependencies of C/K/S/X/F/U/J/Q; new paths must not cross plugins, use lower-layer clocks, add Host pure business helpers, or use machine! scheduling terms. Existing prepare_sign_request call sites must not increase before T18 migration. Retain legacy negative cases.
- Verify: `cargo test --locked --offline -p kamino-agent-component-task-contract`, `cargo test --locked --offline -p kamino-agent-host --test boundaries`

### T04 Parsing, modes, single endpoint, and output contract (R6–R9, R15)
- Contract: yes
- Contract outputs/inputs: argv, environment candidates → checked request and single endpoint or syntax error. PositionReport → text or tx-output/v2.
- Depends on: T02
- Files: U/src/{lib,task,position_input,position_output}.rs, U/tests/{public_surface,write_projection,position_cli}.rs, contracts/position/tx-output-v2.schema.json, fixtures/transactions/position-output.json
- Done when: legacy `U/src/render/write.rs` is for v1 only. Include matrices for four commands, help, input mutual exclusion, complete 64-hex pairing, numeric bounds and >2^53, explicit address, and first non-blank invalid URL without fallback. v2 single output, null reasons, error next actions, sensitive values, and 0/1/2 mapping are checkable. Read commands do not apply write parsing rules.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-terminal --test position_cli --test write_projection --test public_surface`

### T05 Build offline doubles and independent verifiers (R1, R6–R16)
- Contract: yes
- Contract outputs/inputs: existing H/tests/write_acceptance.rs, write_wiring.rs and fixtures → shared scripts, traces, CLI harness inputs and assertions; undeclared calls fail immediately by default.
- Depends on: T02
- Files: H/tests/position_support/{mod,rpc,clock,signer,wire,store}.rs, H/tests/position_harness.rs, fixtures/rpc/position-script.json, fixtures/transactions/position-wire.json
- Done when: both read and transaction transports are replaced; Portfolio/Metrics, external connections, real settings, and real signer are disabled. Fixed clock/slot/hash/nonce, fake sleeper, temp store, temporary Unix socket, and runtime test keys are used. Independently decode shortvec, signature, v0, keys, indices, data, lookup, and trailing bytes; deliberately passing a bare message, wrong signer, or extra calls must all be caught. Provide a shared temp root across processes, not only in-process memory.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_harness`

### T06 Complete reads and endpoint isolation (R1, R9, R14)
- Contract: no
- Contract outputs/inputs: selected endpoint and K account demands → confirmed full scan with slot and consistent account batch.
- Depends on: T03, T04
- Files: Q/src/{lib,task,exchange,position_read}.rs, Q/tests/{public_surface,position_read}.rs, H/src/host/rpc.rs, H/tests/position_endpoint.rs
- Done when: the new read task supports full scan, batching, and context floor, confirms mainnet, and rejects interruption, network mismatch, wrong slot, invalid URL, redirects, and silent failover. The transaction-only transport is fully injectable; 429/timeouts have bounds. Existing query endpoint, response shapes, and retry tests are unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-rpc`, `cargo test --locked --offline -p kamino-agent-host --test position_endpoint --test acceptance --test wiring`

### T07 v0 compilation, reverse decoding, and local signature verification (R10, R12, R14)
- Contract: no
- Contract outputs/inputs: PositionPlan, blockhash → checked message and message digest. message, signature → SignedTransaction.
- Depends on: T03
- Files: S/src/{lib,task,codec,decode,sign,position}.rs, S/tests/{public_surface,position_codec}.rs
- Done when: reuse the T02 compilation core; verify unique payer/signer, allowed program/kind/main-instruction count, length and decode identity. 1232 passes, 1233 is rejected; wrong public key, wrong bytes, wrong signature, or extra signer cannot produce a broadcastable transaction. Legacy vectors are unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-solana-tx`

### T08 Fix simulation packet, fee, and send RPC (R7, R9, R10, R12, R13)
- Contract: no
- Contract outputs/inputs: single endpoint, message or frozen signed bytes → simulation receipt, fee, height, send/status classification.
- Depends on: T03, T05
- Files: X/src/{lib,rpc,task,tests,position}.rs, X/tests/{public_surface,position_rpc}.rs
- Done when: simulate sends a complete transaction with zero placeholders; getFeeForMessage sends only the message. Move getBalance into a named task; verify rent, required post accounts, context, err, and error classification. Submission uses maxRetries=0, verifies returned signature and status count; timeout and not-found are not failure. Verify requests and all negative cases with independent vectors.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-tx-submit`

### T09 Original preview and single claim (R7, R11–R13)
- Contract: no
- Contract outputs/inputs: PreviewRecord, expected revision, Host-injected time → create/load/claim/recordSignature/outcome.
- Depends on: T03
- Files: F/src/{lib,task,preview}.rs, F/tests/{public_surface,preview_store}.rs
- Done when: private directory, file permissions, lock, CAS, atomic persistence, and readability after reopen work. Only one of two racing processes succeeds; corruption, version mismatch, symlink, mid-operation failure, and restart after claim are all rejected. Unknown retains a lookup-able signature; binding bytes are unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-store`

### T10 Confirmation and execution decision machine (R1, R6–R8, R10–R15)
- Contract: no
- Contract outputs/inputs: frozen request, original record, plan, receipt, discrete clock, and effect answers → next task request or unique terminal report.
- Depends on: T03, T04
- Files: C/src/{lib,position_task,position_policy,position_digest,position_execution}.rs, C/tests/{public_surface,position_machine}.rs, fixtures/transactions/position-digest.json
- Done when: the v2 canonical spec has independent fixed vectors; per-field mutation, 299999/300000 ms, clock regression, exact cap equality and one unit over cap are all verified. Every machine cell and reachable path is verified; failures must not ignore advance results. Simulation has no sign/send edge; a pre-sign hash change forces re-simulation; there is no post-sign return-signature edge. Missing explicit authorization returns refusal; no plugin implementation dependency.
- Verify: `cargo test --locked --offline -p kamino-agent-component-write-transaction`

### T11a Versioned decoding and integer arithmetic (R2–R5, R14)
- Contract: no
- Contract outputs/inputs: vendor market, reserve, obligation bytes → checked private fields and fixed-point utilities.
- Depends on: T02, T03
- Files: K/src/{layout,fixed}.rs, K/src/tests/vendor_vectors.rs, fixtures/klend/position/layout.json
- Done when: the table lists vendor field offsets, widths, and units, covering rates, deadlines, group, caps, oracle, and cumulative factors. Wrong version, truncation, overflow, and rounding each have independent vectors; old query outputs unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --lib`

### T11b Full-position interest and risk (R2–R5, R14)
- Contract: no
- Contract outputs/inputs: T11a private fields, slot, and on-chain time → full-position refresh values, before/after health, and each limit.
- Depends on: T11a
- Files: K/src/position_risk.rs, K/tests/position_risk.rs, fixtures/klend/position/risk.json
- Done when: verify interest, price, borrow factor, group, effective max LTV, liquidation, caps, zero denominators, and different comparison rules at equality. The test target directly compiles this private source; T11 later registers the module.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_risk`

### T11 KLend complete position selection and refresh (with T11a, T11b evidence, R1–R5, R14)
- Contract: no
- Contract outputs/inputs: confirmed observation and raw accounts → K private VerifiedPosition, shared refresh prefix, health and rate calculation primitives.
- Depends on: T11b
- Files: K/src/collateral.rs, K/src/collateral/{snapshot,refresh}.rs, K/tests/position_core.rs, K/tests/position_support/mod.rs, fixtures/klend/position/common.json
- Done when: in collateral.rs register T11b's position_risk.rs by path, reuse existing layout/fixed/position selection, ATA, PDA, and instruction utilities, fill in vendor market, reserve, borrow config and time, and check multiple reserves, duplicates in the same record, referrer padding, interest, price, group, thresholds, missing fields, expiry, and emergency mode. Do not duplicate refresh four times. Provide a test-only private module entry for later independent targets, pointing by Rust path to the same source without exporting helpers. Existing read-only vectors remain unchanged item by item.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --lib --test position_core --test collateral --test contract`

### T12 Host simulation flow and effect isolation (R1, R7–R12, R15)
- Contract: no
- Contract outputs/inputs: T03 ports and T10 task answers → Host session with injectable planner. Execution capability is absent by default; RealTaskRunner is not provided yet.
- Depends on: T04–T10
- Files: H/src/host/{mod,machine,position,position_io}.rs, H/tests/{public_surface,position_flow}.rs
- Done when: inject the unique endpoint, clock, nonce, store, two transports, and planner; first run through read, fee verification, simulation, persistence, and single output with a scripted planner. Only task results advance; full simulation works without signing/sending capability. The execution entry is rejected by HostTasks by default; only T18 may connect the official capability. Confirm store failure yields no usable digest; read paths do not enable position tasks. Freeze in advance the single Host task called by T17 and the port implemented by T18.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_flow --test public_surface --test boundaries --test wiring`

### T13 Deposit (R1, R2, R6, R7, R10, R14)
- Contract: no
- Contract outputs/inputs: Deposit(N), VerifiedPosition → complete plan for an existing or atomically created obligation.
- Depends on: T05, T11
- Files: K/src/position_deposit.rs, K/tests/position_deposit.rs, fixtures/klend/position/deposit.json, H/tests/position_cases/deposit.rs
- Done when: planning from existing collateral reuses verification and the builder. Existing position, zero-position metadata with/without, occupied PDA, scan failure, source quota, zero output, rounding, account creation size, and rent each have independent vectors. Submit the CLI cases used by C1, checking the complete transaction and zero signer.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_deposit --test collateral`; the CLI reruns at T17 C1.

### T14 Withdraw (R1, R3, R6, R7, R10, R14)
- Contract: no
- Contract outputs/inputs: Withdraw(N/All), VerifiedPosition → withdrawal plan for fixed cToken.
- Depends on: T05, T11
- Files: K/src/position_withdraw.rs, K/tests/position_withdraw.rs, fixtures/klend/position/withdraw.json, H/tests/position_cases/withdraw.rs
- Done when: partial, full withdraw, rejecting excess, missing ATA, queue, cap, maximum withdrawal boundary, and close-position warning are covered. In particular verify that full withdrawal with debt is rejected as unsafe when so, with no MAX or automatic reduction. Packet and projection agree.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_withdraw --test collateral`; the CLI reruns at T17 C2.

### T15 Fixed-amount repay (R1, R4, R6, R7, R10, R14)
- Contract: no
- Contract outputs/inputs: Repay(N), positive debt on the specified reserve → settle, actual debit, penalty, remaining debt, and RepayV2.
- Depends on: T05, T11
- Files: K/src/position_repay.rs, K/tests/position_repay.rs, fixtures/klend/position/repay.json, H/tests/position_cases/repay.rs
- Done when: debt 100 repaid as 40/100/101 plus fractional remainder, cumulative factor, penalty, minimum residual value, no debt, third-party repayment, wrong mint, and insufficient balance are all checked. Decode every meta cell, discriminator, LE N, and complete refresh; no borrowing, position creation, or extra transfer.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_repay`; the CLI reruns at T17 C3.

### T16 Net borrow (R1, R5, R6, R7, R10, R14)
- Contract: no
- Contract outputs/inputs: Borrow(N), collateralized verified position → net receipt, fee breakdown, debt increase, before/after risk, and BorrowV2.
- Depends on: T05, T11
- Files: K/src/position_borrow.rs, K/tests/position_borrow.rs, fixtures/klend/position/borrow.json, H/tests/position_cases/borrow.rs
- Done when: first borrow and additional borrow, empty slot, referrer, ATA account creation, fee half-rounding/minimum/zero, non-zero fee vector, gross liquidity, utilization equality, borrow cap, deadline, borrowing disabled, over LTV, no collateral, and wrong destination all have evidence. Compare instructions cell by cell and verify the net increase is exactly N.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_borrow`; the CLI reruns at T17 C4.

### T17 Stepwise registration and CLI acceptance (R1–R11, R14, R15)
- Contract: no
- Contract outputs/inputs: T12 session, T13–T16 private planners and cases → official kamino-agent simulation entry.
- Depends on: T12–T16
- Files: K/src/{lib,position}.rs, K/tests/public_surface.rs, H/src/{main,position_cli}.rs, H/tests/{position_cli,position_modes}.rs
- Done when: this PR only adds the entry, static registration, and test wiring. K exports only one PositionPlannerTask; the private registry uses exhaustive match and returns UnsupportedOperation when unregistered. C0 wires grammar and endpoint while valid execution stays locked. C1 registers deposit, C2 adds withdraw, C3 adds repay, C4 adds borrow; each commit adds that operation's H/tests/position_cases case and reruns all previous tests. Use the same argv→Host entry and isolated transport; verify default and --simulate-only × TTY/pipe × text/JSON × no socket, independently decode the complete transaction, and check signer, prompt, send, and status counts are all 0. Also test the binary with --help, invalid modes, and unauthorized execution; do not use real RPC to test success. Record SHA, case count, and result for each of C0–C4.
- Verify: from C0, `cargo test --locked --offline -p kamino-agent-host --test position_modes --test write_wiring --test acceptance`; from C1, each step runs `cargo test --locked --offline -p kamino-agent-host --test position_cli`, `cargo test --locked --offline -p kamino-agent-plugin-klend --test public_surface`. At C4 also run `cargo test --locked --offline --workspace --all-targets`.

### T18 Shared confirmation, signing, sending, and tracking wiring (R7, R8, R11–R15)
- Contract: no
- Contract outputs/inputs: T10 requirements, T12 execution port, T17 four commands → independent signer and signing/sending receipts; release policy controlled by D1.
- Depends on: T17
- Files: H/src/host/tasks.rs, H/src/host/tasks/{authorization,execution}.rs, H/tests/{position_execute,position_replay,position_tracking}.rs, J/src/{lib,client}.rs, J/tests/{public_surface,signer_client}.rs, crates/host/signer/tests/e2e.rs
- Done when: official configuration is off by default. Only with explicit D1 B approval may the version-reviewed official wiring enable it; URL, environment, test build flags, or arbitrary HostConfig must not escalate permission. The unapproved build still runs the same execution machine in a fully isolated assembly. Two separate processes successfully re-validate and race on the same temp root, including exact original deadline, per-field tampering, and duplicate claim. Check identity, fee/rent, re-simulation, pre-sign hash change, post-sign expiry, wrong signature, wrong returned signature, timeout, duplicate, resend 0–2 times, processed, finalized, chain error, and unknown all have ordering and exact byte counts. Keep no key/control dependency; J wraps prepare_sign_request in a task, and legacy Host direct calls and signer e2e tests migrate together. The v1 RealTaskRunner bare sign/submit/resend entries must not grant new-version execution authority; pin them to rejection, and v2 goes only through checked ports.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-signer-client`, `cargo test --locked --offline -p kamino-agent-host --test position_execute --test position_replay --test position_tracking --test write_boundaries --test signer_boundary_audit --test position_cli`

### T19 Documentation, output migration, and manual smoke (R7–R10, R15, R16)
- Contract: no
- Contract outputs/inputs: actual release policy, v2 schema, and CLI → consistent descriptions, examples, and staged smoke records.
- Depends on: T18
- Files: README.md, docs/signing/{README,limits,signer-host}.md, H/tests/mainnet_smoke.rs, H/tests/position_docs.rs
- Done when: docs clearly explain current approval status, public RPC privacy, sockets, four commands, v1 migration, TTL, expiry, and signature lookup. Keep the read-only smoke; write smoke must be ignored with environment opt-in, wire only the simulation capability, and never call signer/send/status. Early refusal is marked incomplete simulation, program err is marked simulation failure, and only a real pass reports success. Manual smoke must not be included in CI or a release gate.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_docs --test mainnet_smoke`, `cargo test --locked --offline -p kamino-agent-host --test mainnet_smoke -- --list`. Ignored tests are not run here.

### T20 Director independent acceptance (R1–R16)
- Contract: no
- Contract outputs/inputs: each PR SHA, D1–D4 decisions, and offline commands → item-by-item evidence, unproven gaps, and release readiness.
- Depends on: T19
- Files: Director-only `plans/20261225T1140Z-position-management/acceptance.md` or equivalent Orca acceptance record; no program changes. Engineering workers do not write plans.
- Done when: the Director reruns in an isolated environment with outbound network blocked, no real keys/keychain, clean HOME/XDG, and available offline Cargo cache. Record version, command, fixture, input, expected, actual, exit code, trace, decision, and gap per R. Verify all four actually simulate, rejected branches do not sign/send, and outbound connections/real signatures/real sends are all 0. Check C0–C4 records; unproven items do not pass, and a skipped smoke does not block. D1 A explicitly states mainnet is simulation-only.
- Verify: all offline commands in [architecture.md](architecture.md) section 8. Also `git diff --check`, `git status --short --branch`.

---

## Live regression fix addendum tasks (revised by Director of Architecture Design, requirements alignment checked by Director; see amendments)

The Files below use the §1 abbreviations; tests are each crate's tests/<name>.rs. P(crate) = `cargo test --locked --offline -p <crate>`. New public surface synchronizes lib.rs and public_surface; no test backdoors. T21 freezes shared contracts first, T22–T26 may run in parallel (verified independently with scripted answers), T27 wires, and T28 is Director re-verification. tx-output/v2 was not publicly released; keep v2 and update schema/negative cases/migration docs.

### T21 Shared types and tasks (R1, R9, R10, R14, R15)
- Contract: yes
- Contract outputs/inputs: D checked ScanEvidence, AccountDemand, ObservedBatch, PositionSnapshot, PositionFailure; A aligned typed inputs/outputs for ReadPositionSnapshotTask/PositionPlannerTask/SimulatePositionTransactionTask; PositionTaskResult<T> (or ProcessResult<Result<T,PositionError>>).
- Files: D/src/position.rs, A/src/contracts.rs, contracts/position/tx-output-v2.schema.json, D/tests/position_data.rs, A/tests/position_contracts.rs.
- Depends on: none
- Done when: incomplete batches cannot be constructed, absence cannot impersonate unread; early refusal can seal a report without wallet/mint while success cannot; error codes round-trip; schema positive/negative cases and deserialization updated; staged migration stays compilable.
- Verify: P(kamino-agent-data), P(kamino-agent-component-task-contract)

### T22 RPC observation (R1, R9, R14)
- Files: Q/src/{position_read,task}.rs, Q/tests/position_read.rs, fixtures/rpc/position-script.json
- Depends on: T21
- Done when: keep cross-page different-slot rejection; 500→500, 500→501, 485888222→485888225 succeed and preserve real S/F/B; 499, missing context, below exploration floor, length mismatch, truncation, duplicates, and wrong genesis each have localization; all-null and no-response are distinguishable; check endpoint/confirmed/minContextSlot per packet; Q distinguishes temporarily unavailable/incomplete integrity/unsupported configuration.
- Verify: P(kamino-agent-plugin-rpc)

### T23 Position selection and asset closure (R1–R5, R14)
- Files: K/src/{position,position_deposit,position_withdraw,position_repay,position_borrow,position_risk}.rs, K/src/collateral/{snapshot,refresh}.rs, K/src/layout.rs, K/tests/position_*.rs
- Depends on: T21
- Done when: K re-derives the complete reference from B (deposit/borrow reserves, oracle/TWAP, mint, token programs, vault, own ATA, referrer, Clock, PDA/metadata); explicitly reject non-member, unique becomes multiple, zero position becomes existing, PDA occupied, position disappeared, swapped reserve/oracle, missing non-target debt, wrong ATA, stale price, and unsupported configuration one by one; stable addresses with changed amounts are recomputed from B; prices are verified with on-chain time/real oracle, never local time; automatic selection/creation re-scans and reviews at T≥B (≤32 slots, one refetch); missing/out-of-bounds returns SnapshotIncomplete; complete same-batch positive cases for all four operations.
- Verify: P(kamino-agent-plugin-klend)

### T24 Simulation evidence (R7, R9–R12, R14)
- Files: X/src/{position,rpc}.rs, K/src/{position_core simulation verification task}, X/tests/position_rpc.rs, K/tests/position_core.rs
- Depends on: T21
- Done when: simulation packet is independently decoded; K provides required post-simulation accounts and expected changes (including expected creation/close); X supplies the latest floor to blockhash/fee/simulation supporting minContextSlot and verifies responses (simulation not earlier than B/selection review/blockhash context); K verifies the same readback, with decisions for newer-valid, regression, missing account, wrong diff, creation, and close; err=null with insufficient required evidence is still rejected.
- Verify: P(kamino-agent-plugin-tx-submit), P(kamino-agent-plugin-klend) --test position_core

### T25 Single decision terminal state (R7, R8, R10–R15)
- Files: C/src/{position_task,position_policy,position_execution}.rs, C/tests/position_machine.rs
- Depends on: T21
- Done when: parsed requests first enter PositionTask; each effect returns failure with stage/fixed code; inject failure per requirement (including damaged preview without mint) so every path has a unique terminal state, no effect after refusal, and policy refusal performs zero chain reads; state mapping refused/needs_preview/simulation_failed/rejected/failed/unknown is correct; uncertain delivery never downgrades to unsent; simulation reuses K verified answers; remove test expectations that fill fields to force planning.
- Verify: P(kamino-agent-component-write-transaction) --test position_machine

### T26 Projection and delivery (R15)
- Files: U/src/position_output.rs, U/tests/{position_cli,write_projection}.rs, HostIo in H/src/host/mod.rs, fixtures/transactions/position-output.json, output migration docs
- Depends on: T21
- Done when: early refusal can project a complete report without wallet/mint (unknown fields null + unique missingReasons per field); text/JSON share the same source, schema/sensitive-string comparison; sensitive projection rejection, pre-write failure, partial write, and stderr failure are injectable with no second document/leak; after sealing, projection/write failure retains the report and delivery evidence.
- Verify: P(kamino-agent-plugin-terminal)

### T27 Official wiring (R1, R7–R15)
- Files: H/src/position_cli.rs, H/src/host/{position,position_io,machine,rpc,tasks}.rs, H/tests/{position_flow,position_endpoint,position_modes,position_cli,position_execute,position_replay,position_tracking}.rs, H/tests/position_support/rpc.rs
- Depends on: T22–T26
- Done when: normal Host delivery only goes Terminal→ProjectReport→WritingOutput→Reported; business failure also emits exactly one stdout, empty stderr, exit 1; remove the TaskStopped→Failed bypass; parse help/syntax before store, and explicit wallet does not depend on binding; remove FixturePlanner input override (official adapter injects only transport/clock/store/I/O/isolated signer); flip old assertions that treated empty output as success; for four commands × explicit/binding × text/JSON × default/explicit simulation, check stdout/stderr/exit/effect count/resource release per case (including 429, timeout, planner source code, fee/rent, projection failure); retain query/binding cli-output/v1 regression.
- Verify: P(kamino-agent-host) --test position_flow --test position_endpoint --test position_modes --test position_cli --test position_execute --test position_replay --test position_tracking --test boundaries --test public_surface --test write_boundaries --test signer_boundary_audit --test acceptance --test wiring

### T28 Real vectors and Director re-verification (R1–R16)
- Files: add fixtures/rpc/position-mainnet/ recordings and manifest, H/tests/{position_cli,mainnet_smoke}.rs, H/tests/position_cases/*, Director separately records acceptance.md
- Depends on: T27
- Done when: replay recorded real sequences offline with public vectors (wallet Cv4Yf…, market 7u3He…, obligation FWNcAv…, reserve D6q6…; deposit 1000 and legal units for the other three commands), preserving actual slot, address order, public account bytes, source time, expectations, with credentials/private data removed; record per case the last RPC, decision code, and output through official wiring; also the Director explicitly opts in with KAMINO_RUN_MAINNET_SMOKE=1 on the ignored test to record/observe real read-only sequences (optional unsigned simulation, never execute); the four successes additionally prove with complete feasible vectors that simulateTransaction occurs and signer/send/status are 0; inapplicable real positions must be explicitly rejected and marked incomplete simulation; manual live runs are not a release gate, and offline recording regression and local counterexamples must pass; the Director runs fmt/check/workspace all-targets/doc and R1–R16 supplemental verification in an isolated outbound-blocked environment and updates acceptance.md.
- Verify: in isolated environment `cargo fmt --all -- --check`, `cargo check --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --doc`

## Scope pricing and simulation-only addendum (T29–T38)

On 2026-12-26 the chairman chose A and requested adding a Scope oracle plugin, wrapping decoding as a task machine invoked externally. The following T29–T38 are additional slices, matching architecture.md §9–§14. Original T01–T28, R1–R16, and D1–D4 are unchanged.

Path abbreviations H=crates/host/cli, D=crates/data/shared, A, C=crates/components/{task-contract,write-transaction}, Q, O, K, Sx, X, U=crates/plugins/{rpc,scope,klend,solana-tx,tx-submit,terminal}, F=fixtures/rpc/position-scope-mainnet, G=fixtures/klend/position/scope. Files are each slice's writable boundary; expand braces and treat non-existent files as proposed additions. The original four cases and manifest under fixtures/rpc/position-mainnet/ are unchanged. Vendor is unchanged.

In Verify, P(name) means cargo test --locked --offline -p name; add --test <name> for a single target. W means cargo check --locked --offline --workspace --all-targets. Every named target must execute non-zero cases. Use outbound-blocked isolation, temporary HOME/XDG/TMPDIR, prepared offline Cargo cache, CARGO_NET_OFFLINE=true, fixed clock, no real keys; manual smoke is limited to T38. Each slice first lists counterexamples that make wrong implementations fail, then passing evidence. Do not substitute live runs for local contract tests.

### T29 Freeze public originals, corrected data, and independent price vectors (R1, R6, R9, R14, R16)
- Contract: no (evidence slice)
- Contract outputs/inputs: public originals, corrected expected prices, and B evidence → read-only vectors for T30/T32/T33/T37.
- Depends on: none. The Director already completed one public read-only capture on 2026-12-26; no recapture needed.
- Files: F/{README.md,manifest.json,independent-exploration-capture.json,scope-types-and-feed-decode.json,expected-corrected.json,cli/*}, H/tests/position_scope_capture.rs
- Done when: source originals are provided by the Director from memory/2026-12-26-scope-capture/, scan for sensitive data first, and tests must not depend on personal home directories. Preserve originals, source hash, designated scope-types 1.0.0 commit, mainnet owner, and independent result. Verify the last GMA request and 21 raw responses match batch.accounts. Derive the four rows of architecture §9.1 from raw bytes and independent arithmetic, including B Clock 1798233425, spot 180/120 seconds, emergency all 0, and full u128 debt. Exact big-integer expected values use decimal strings. Do not cite wrong summary values as oracle. Distinguish original T28, independent GMA, old CLI rerun, and future new CLI. Do not splice in anything without real success.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_scope_capture`. Reordering, missing one entry, lamports or one byte change, misusing summary and time, and truncating u128 must all be detected. Verify recordings contain no signer, secret key, credentials, send, or status query.

### T30 Shared data, authority, task declarations, and plugin registration (R1, R6–R11, R14–R16)
- Contract: yes
- Contract outputs/inputs: first freeze architecture §10.1's five type contracts, error causes, B and T evidence, per-round usage ceilings, and legal/illegal examples.
- Depends on: none. Use §9.1 as the value domain, independent of plugin implementation.
- Files: Cargo.toml, Cargo.lock, O/Cargo.toml, O/src/lib.rs (crate shell only), H/Cargo.toml, D/src/{lib,position,oracle}.rs, D/tests/{position_data,oracle_data}.rs, A/src/contracts.rs, A/tests/{contracts,position_contracts,public_surface}.rs, H/tests/{boundaries,write_boundaries,public_surface}.rs, contracts/position/tx-output-v2.schema.json; if original descriptors need adjustment, synchronize type-compatible adapters in H/src/{position_cli,host/position}.rs in this slice without adding new capabilities.
- Done when: shared objects have private fields and checked construction, preserve executable, source address, and batch association, and distinguish NoExternalDecode from missing answer. Reject duplicates, out-of-range, wrong B, invalid identity, missing usage, and forged deserialization. A has only TaskKind, Input, Output, AUTHORITY; new tasks are all ReadOnly. Workspace registers O, H depends on O, and O's official dependencies contain only kernel/data. Dependency checks cover all plugin pair directions, clock, outbound network, signing/sending authority, and public surface. Old contract transitions must compile and must not turn bare plans into authorized plans. Schema retains simulated with digest/expiresAt both null. Cargo.lock only gains local dependency graph entries and adds no remote resolution. If the lockfile must be regenerated, only this slice updates with offline data and then performs locked verification.
- Verify: W; P(kamino-agent-data); P(kamino-agent-component-task-contract); P(kamino-agent-host) --test boundaries --test write_boundaries --test public_surface. Check actual descriptor types and that original shared write, preview, and signing/sending authority counts do not increase.

### T31 Q real single-batch RPC capability (R1, R9, R14)
- Contract: no
- Contract outputs/inputs: reuse position_read.rs:637–742, provide a final batch call accepting original scan S and highest explored slot, without a second implicit scan.
- Depends on: T30
- Files: Q/src/{lib,position_read,task}.rs, Q/tests/{position_read,state_machine,public_surface}.rs, Q/tests/fixtures/position_scope_batch/*
- Done when: request minContextSlot=F, response B≥F, preserve address order, null, executable, owner, lamports, and bytes exactly. Never silently truncate, reorder, backfill in batches, or use exploration cache. Distinguish unavailable, incomplete, and explicitly unsupported. No in-plugin retry, sleep, or endpoint switching.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-rpc --test position_read --test state_machine --test public_surface`. Can be verified independently with synthetic transport; T37 later connects originals. Cover S<F=B, S<F<B, callerFloor maximum, B<F, truncation, all null, duplicates, cross-slot pages, cap, unavailable, 429, missing context, data cap, and single-batch over-limit. Verify exactly one final GMA and confirmed per packet.

### T32 O new Scope plugin and decode task machine (R6, R14, R16)
- Contract: no
- Contract outputs/inputs: expose only the decode task and necessary declaration entry; implement Accepted, CheckingFeed, DecodingEntry, Sealing and seven mutually exclusive terminal states per architecture §11.
- Depends on: T29, T30
- Files: O/src/{lib,task,layout,decode}.rs, O/tests/{decode,state_machine,public_surface}.rs, O/tests/fixtures/*. T30 reserves necessary offline test dependencies; O does not depend on other plugins.
- Done when: private functions handle 28712 bytes, header, 40+56×i, decimal numbers, and on-chain time, without RPC, Clock reads, KLend rules, or signing/sending. The shared table handles four positions at once, with position determined by array index. Only full success yields checked facts and SimulationOnly; any failure yields no partial output. Each cycle consumes one item; terminal states cannot advance.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-scope`. Verify real 13/456/175/462 raw values and all-zero trailing fields; additionally test 0/511/512, wrong owner, wrong feed, executable, truncation, unknown version, wrong discriminator, zero values, invalid time, update slot above B, first/last item failure, duplicate demands, and cross-batch replacement. Exhaust table transitions, illegal events, all terminal states, and actual run responses. The tested program must not generate its own expected values.

### T33 K dependency closure, Clock, decode demands, and price consumption (R1, R6, R9, R14)
- Contract: no
- Contract outputs/inputs: add an explicit batch port to original K sources; exploration only produces demands; B reconstructs all deposit/borrow, targets, and roles, checks Clock and optional absence, stores T, and refetches the whole round at most once on drift or out-of-bounds.
- Depends on: T29, T30. Inject scripted batches and shared-type fact doubles; no need to wait for T31 or T32.
- Files: K/src/{lib,rpc,layout,position,position_risk,position_oracle}.rs, K/src/collateral/snapshot.rs, K/tests/{position_batch,position_risk,position_oracle,public_surface}.rs, G/oracle/*
- Done when: separate account validation from observation consumption; do not require O answers before demands are produced. K privately keeps reserve/usage mapping and supports only single-segment configuration. Check returned facts against original inputs, complete position set, identity, and source restrictions; perform exact conversion per reserve plus time, deviation, heuristic, and disabled checks. Narrow usage for the whole position. Compatibility entries cannot bypass; original Pyth stays unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_risk --test position_oracle --test public_surface`. Prove B can independently plug into price checks. Test new creation, explicit selection, automatic selection, T=B/T>B, 32/33 slots, wrong selection, stale values across rounds, wrong Clock, future price, cap and one extra second, deviation exactly at threshold, exponent 36/37, scaling to zero, all-zero chain, unsupported multi-segment, two reserves sharing a table, only non-target wrong, target not in original position, and mismatched TWAP.

### T34 C simulation-only state and U report (R7, R8, R10–R15)
- Contract: no
- Contract outputs/inputs: PositionTask accepts plan and restrictions through a single entry; restricted success follows an independent transition, simulated carries receipt, submitted=false, signature/digest/expiresAt=null, with no StorePreview or preview-expiry prompt.
- Depends on: T30. Inject checked planning answers.
- Files: C/src/{lib,position_task,position_policy}.rs, C/tests/{position_machine,public_surface}.rs, U/src/position_output.rs, U/tests/{position_cli,write_projection}.rs, fixtures/positions/scope-output/*
- Done when: with an existing valid confirmation but restricted re-planning, ExecutionDisabled precedes re-simulation, CheckSignerIdentity, ClaimPreview, Sign, Submit, Status. Invalid original previews follow the existing two exits. C owns effects and U only projects. Intermediate compatibility adapters are limited to the legacy non-Scope flow; T35 removes the official bare-plan entry.
- Verify: `cargo test --locked --offline -p kamino-agent-component-write-transaction --test position_machine --test public_surface`, `cargo test --locked --offline -p kamino-agent-plugin-terminal --test position_cli --test write_projection`. Enumerate reachable combinations and forbidden effects over "mode × restriction × original confirmation state × observation result × simulation result", including valid old digest, overdue, missing, marker removed, unrestricted control, early refusal, simulation failure, delivery failure, and no duplicate report.

### T35 H official wiring and simulation context (R1, R7–R15)
- Contract: no
- Contract outputs/inputs: official adapter goes single endpoint Q→K demands→typed O call→K planning→C decision.
- Depends on: T31, T32, T33, T34. Can start with doubles; official enablement and merge additionally depend on T36 passing (merge T36 first, then T35).
- Files: H/src/{position_cli,host/position,host/position_io,host/rpc,host/tasks}.rs, H/tests/{position_harness,position_flow,position_modes,position_endpoint,position_execute,position_scope_wiring,write_wiring}.rs, C/src/position_task.rs (only remove transition entry), H/tests/position_support/*, X/src/position.rs, X/tests/position_rpc.rs. If old T28 end-point assertions need synchronized migration because the official path switched, H/tests/{position_cli,position_cases/mainnet}.rs only change historical sequence verification; new complete cases belong to T37.
- Done when: verify descriptors item by item; Host does not read private fields or redo policy. Pass real B, T, and blockhashContextSlot into compilation, X simulation, and K receipt verification. Remove per-item cache impersonating B, side-table lamports, pre-read block time, and the official bare-plan entry. Refetch clears all data from the previous round; use real page counts, absence, and order. Hand subtask errors to the unique PositionTask; leave no fake success or downgrade entry.
- Verify: W; `cargo test --locked --offline -p kamino-agent-host --test position_scope_wiring --test position_flow --test position_modes --test position_endpoint --test position_execute --test write_wiring`; `cargo test --locked --offline -p kamino-agent-plugin-tx-submit --test position_rpc`. Use spies to prove exploration data differing from B still defers to B, shared table decodes once, and no decoding occurs without Scope; T>B with newer or older blockhash requests and acceptance floors agree. Wrong descriptor, mid-way failure, and old confirmations all have no unauthorized effect.

### T36 K full-position refresh, four operations, and transaction evidence (R1–R6, R10, R14)
- Contract: no
- Contract outputs/inputs: all old deposits/borrows and new targets each pass price checks first; on-chain and local refresh roles agree.
- Depends on: T33. Use checked fact doubles, independent of H.
- Files: K/src/{position,position_core,position_deposit,position_withdraw,position_repay,position_borrow}.rs, K/src/collateral/refresh.rs, K/tests/{position_core,position_deposit,position_withdraw,position_repay,position_borrow}.rs, K/tests/position_support/*, G/actions/*, Sx/tests/position_codec.rs
- Done when: all four operations consume the same round's refreshed values; merely calling refresh then using old values is not allowed. Keep one RefreshReserve per reserve, sixth meta as read-only feed, correct placeholders and order, one RefreshObligation, and a single V2 main instruction. No added Farm operations, extra pricing instructions, or transaction splitting. With Scope present, do not drop restrictions because of a non-target or new creation.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_core --test position_deposit --test position_withdraw --test position_repay --test position_borrow`, `cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`. Verify R2 deposit floor/ceil, zero position and source quota; R3 partial, full withdraw, and health; R4 fixed amount, no debt, over-repay, and residual; R5 first borrow and addition, net amount, fee-inclusive debt, and LTV. Cover >2^53, u64 boundaries, stale, both Farm types, emergency, missing price, oversized transaction, and original Pyth comparison. Independently decode message and accounts.

### T37 Four-operation official offline replay, docs, and manual acceptance entry (R1–R16)
- Contract: no
- Contract outputs/inputs: test Q, O, K packet by packet with T29 raw final GMA; if independent capture exploration order differs, replay in layers and state the boundary, without chaining it after the old CLI. Keep T28 file integrity and historical prefix regression.
- Depends on: T29, T35, T36
- Files: H/tests/{position_cli,position_replay,position_docs,mainnet_smoke,position_scope_cli}.rs, H/tests/position_cases/{mainnet,scope}.rs, G/cli/*, F/replay/*, README.md, docs/position-scope.md. Originals and T29 expected values must not be modified.
- Done when: additionally provide four legal complete synthetic RPC scripts through the official Host, real plugins, and isolated transport, covering default and --simulate-only, explicitly marked synthetic. Scope-only and non-target Scope execute counterexamples must be rejected from the official entry. Docs list version limits and output with no usable confirmation.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_scope_cli --test position_cli --test position_replay --test position_docs --test position_execute --test legacy_write_lock --test boundaries`. Each successful simulation runs exactly once with exit 0; actual simulation failure runs once with exit 1; early refusal runs 0 times with exit 1; syntax error exit 2. For Scope, all signer connections, signatures, send, status, and executable preview writes are 0. Verify complete v0 zero-signature placeholders, confirmed, sigVerify=false, replaceRecentBlockhash=false, fee/rent, B/T floor, err, post accounts, and the unique v2 report. When transaction truth cannot be obtained, list gaps explicitly; sensitive data must not enter output.

### T38 Director independent acceptance and per-item decision (R1–R16)
- Contract: no
- Contract outputs/inputs: Director independent acceptance record and de-identified observation attachments.
- Depends on: T37
- Files: Director-only plans/20261225T1140Z-position-management/{acceptance,amendments,README}.md, plans/README.md; also retain de-identified observation attachments. If live runs obtain complete new vectors, the Director separately stores them under F/post-integration/ with raw exchanges, manifest, and expected results, replayed along T37 tests. This slice modifies no implementation or old vectors.
- Done when: record baseline, data source, B/T, duration, batch size, RPC and effect counts, state, exit code, limits, and unproven items per case. Put real prices, legal unsigned flow, and the four original real-position results in three columns; ignored test passes cannot substitute for success evidence.
- Verify: in isolation `cargo fmt --all -- --check`, W, `cargo test --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --doc`. Check old originals unchanged, no real keys, no outbound connections, no new mainnet execute behavior. Non-Scope confirmation, submission, and uncertain results all use doubles.
- Director manual observation: the existing single capture suffices for T29. If a new version performs live observation per original R16, only the Director explicitly sets KAMINO_RUN_MAINNET_SMOKE=1 and selects only the ignored mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing in H/tests/mainnet_smoke.rs. Use isolated empty HOME/XDG/TMPDIR, no signer configured, explicitly select original wallet, market, obligation, and D6q6…, public endpoint, four commands at 1000 each, withdraw uses collateral-base-units and the rest liquidity-base-units. Use default or --simulate-only, record each command separately, no real key, no execute, no send, no status query. Do not substitute 37Jk… repayment for the original USDC case. If not run or blocked by a real-position restriction, mark "live success unproven" per item. If valid conditions exist yet the case still fails due to an implementation error, return the corresponding slice.

### T39 Fix real SPL Mint account validation (R1–R6, R14)
- Contract: no
- Contract outputs/inputs: reuse K's existing mint validation contract; only fix interpretation of the real standard SPL Mint 82-byte layout, without changing other roles or behavior.
- Depends on: T33, T36
- Files: crates/plugins/klend/src/collateral/snapshot.rs, crates/plugins/klend/tests/position_support/mod.rs, crates/plugins/klend/tests/{position_batch,position_deposit,position_withdraw,position_repay,position_borrow,position_core}.rs, crates/host/cli/tests/position_support/rpc.rs (only change the test support fake mint fixture to the real SPL Mint layout; do not change host test logic)
- Done when: T37 found a production defect—legacy validate_mint_account treated SPL Mint bytes[0..32] as the mint address, but the real SPL Mint base layout is 82 bytes: 0..4 COption mint_authority tag, 4..36 mint_authority, 36..44 supply, 44 decimals, 45 is_initialized, 46..50 COption freeze_authority tag, 50..82 freeze_authority; mint identity is verified by the account address itself, not read from bytes. Change to accept only owner==token program, len==82 (Token-2022/extension still rejected), valid COption tags (0 or 1), decimals matching reserve, is_initialized==1; everything else unchanged. Update all test mint fixtures to the real SPL Mint layout; add positive cases (T29 real USDC/cbBTC mint bytes pass structural validation) and negative cases (wrong owner, len, decimals, uninitialized, illegal COption tag, old fake layout rejected). Original Pyth/Scope/four-operation business behavior unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_deposit --test position_withdraw --test position_repay --test position_borrow --test position_core`, `cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`, `cargo fmt --all -- --check`, `cargo check --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --all-targets` all green. T37 rebases after this slice merges, the four synthetic RPC scripts switch to the real SPL Mint layout (no more normalizing to a fake layout), and docs remove that artificial normalization note.

### T40 Public evidence: stale/Farm supplemental capture freeze and independent vectors (R1, R14, R16, R17, R18)
- Contract: no
- Depends on: Director supplemental capture already completed (/Users/tszkinlai/.orca/bots/bot/memory/2026-12-26-scope-capture/farm-batch-capture.json, 24 entries; summary farm-batch-summary.json), frozen per authorization.
- Files: fixtures/rpc/position-farm-mainnet/{README.md,manifest.json,raw/*,expected-corrected.json}, crates/host/cli/tests/position_farm_capture.rs. Original T29/T37/T38 fixtures remain unchanged.
- Done when: the same batch includes Clock, complete dependencies, Farms program, USDC FarmState/UserState, cbBTC FarmState, payer, and the original 24 accounts, preserving null/bytes, order, owner, executable, slot, time, and SHA-256 item by item; independently verify PDA/bump (USDC UserState 4jbT… bump 254, market authority 9Drv… bump 248), Farm/User layout, authority, interest, and the four decisions; correct full u128 debt 1511607529512508577549771 (low 64 bits 7533136453079928267 must not be treated as principal); verify 0/1663 cross-slot price difference, USDC same-slot status=0/cbBTC cross-slot status=63, and three stale bits 111; wrong seed, wrong layout, truncated u128, and hash changes must be detected.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_farm_capture`

### T41 Private common contract: Farm/stale demands, pending refresh values, and failure table (R1, R8, R14, R17, R18)
- Contract: no
- Depends on: chairman approval of T40–T48 scope (approved)
- Files: crates/plugins/klend/src/position_farm.rs, crates/plugins/klend/src/lib.rs (private registration), crates/plugins/klend/tests/position_farm.rs
- Done when: define demands derived from action, complete position, target configuration, and source; target and non-target pending stale refresh values; mandatory current-round valid prices; checked pairing; usage ceiling; and failure table; no new public constructors, no public Farm DTO/flags/instruction kinds/new TaskKind/schema; cover 64 combinations of four actions × four target-side configurations × four non-target configurations with pure rules; sources and old APIs are not loosened.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_farm --test public_surface`

### T42 B and accounts: stale/Farm role validation and executable set (R1, R9, R14, R17, R18)
- Contract: no
- Depends on: T41 (real vectors supplemented in T40)
- Files: crates/plugins/klend/src/collateral/snapshot.rs, crates/plugins/klend/src/layout.rs, crates/plugins/klend/src/position_farm.rs (only add private layout submodule declaration / T42 necessary private wiring), crates/plugins/klend/src/position_farm/layout.rs, crates/plugins/klend/tests/position_batch.rs
- Done when: exploration and B contracts agree, and one side does not require accounts from the other side; verify roles, exact executable set (Token Program and fixed Farms program executable; FarmState/UserState/feed/Clock data accounts non-executable; fix snapshot.rs:1122); verify complete PDA/bump, Farm/User owner, lengths 8336/920, discriminator, delegate/authority, delegated, delegatee=obligation, owner=wallet, stake u128, and same-batch data; separate missing account from unread; stale bits admitted only by action/source; everything else keeps original rejection.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_farm`

### T43 Interest and health: refresh with explicit new prices, fix repay pre-operation risk (R2–R5, R14, R15, R17)
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_risk.rs, crates/plugins/klend/src/collateral/refresh.rs, crates/plugins/klend/src/position_repay.rs (risk input), crates/plugins/klend/tests/position_risk.rs
- Done when: target and non-target stale Scope reserves each first obtain an explicit valid price; refresh accrues interest with the explicit new price; postconditions pass before refreshing obligation; prohibit same-slot None paired with old full flags; verify LastUpdate.slot=B, timestamp=Clock, stale cleared, ALL_CHECKS, valid factors; zero time delta does not skip price verification; K/position_repay.rs:632 pre-operation risk uses refreshed health_after (not B's original cached health_before); deliberately opposite old B summaries do not change this round's decision; other price/risk rejections unchanged.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_risk --test position_repay`

### T44 Instructions: V2 Farm meta automatic sync and four-operation transaction evidence (R2–R6, R10, R14, R17, R18)
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_deposit.rs, crates/plugins/klend/src/position_withdraw.rs, crates/plugins/klend/src/position_borrow.rs, crates/plugins/klend/src/position_farm.rs (only add private metas submodule declaration), crates/plugins/klend/src/position_farm/metas.rs, crates/plugins/klend/tests/{position_deposit,position_withdraw,position_repay,position_borrow}.rs, crates/plugins/solana-tx/tests/position_codec.rs
- Done when: neither same-slot failure nor non-target failure may omit RefreshReserve; the V2 main operation adds the correct side's UserState/FarmState/Farms program cells or placeholders (deposit/withdraw Collateral indices 14/15/16; repay/borrow Debt indices 9/10/12 or 12/13/14; when configuration is empty, two readonly KLend ID placeholders + Farms program), retaining trailing deposit reserves; no extra V1 Farm refresh, no one-sided/swapped/extra account/wrong flag; repay/borrow target debt farm empty is unaffected by collateral configuration; verify complete prefix and V2, transaction 1232/1233 bytes, independently decode addresses/read-write/signatures/actual debit/order.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_deposit --test position_withdraw --test position_repay --test position_borrow`; `cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`

### T45 Receipts: FarmState/UserState post readback and position evidence (R3, R7, R10, R14, R17, R18)
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_core.rs, crates/plugins/klend/tests/position_core.rs (only add crates/plugins/tx-submit/src/rpc.rs and crates/plugins/tx-submit/tests/position_rpc.rs if the strengthened post executable verification is adopted)
- Done when: B and the plan derive the complete list; in the same post readback verify FarmState/UserState listed as Existing, owner/identity/authority/liveness/non-zero lamports/fixed fields, User final stake matching actual post obligation and cross-checked with quote; the two Farm total fields agree, and total increase/decrease is checked against the signed diff between B old user and post user; unchanged stake may skip CPI; rewards may update legitimately so whole-page equality is not required; for close, verify conditions first and user zeroed after close; distinguish non-target fresh from V2 marked stale again; retain all original T24 evidence; reject fake success, missing account, total off by one, or another party changing vault.
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_core` (if strengthened, also `cargo test --locked --offline -p kamino-agent-plugin-tx-submit --test position_rpc`)

### T46 Official enablement: checked-entry narrowing and simulation-only (R1–R15, R17, R18)
- Contract: no
- Depends on: T42, T43, T44, T45
- Files: crates/plugins/klend/src/position.rs, crates/plugins/klend/src/position_oracle.rs, crates/plugins/klend/src/{lib,position_deposit,position_withdraw,position_repay,position_borrow}.rs (necessary read/planning entry wiring), crates/host/cli/tests/position_scope_wiring.rs, crates/components/write-transaction/tests/position_machine.rs
- Done when: the double-reserve stale plus old position / already-staked combination enters only the checked entry; take the strictest usage from source ceiling and extension capabilities, with no downgrade or upgrade; NoExternalDecode does not bypass extension capabilities; old bare plan entry rejects restricted inputs; old valid confirmation reading a restricted plan returns ExecutionDisabled before any effect; non-Scope legacy flow and R11–R13 unchanged; official four-operation wiring proves successful simulation, early refusal, timeout/failure leave signer/signature/send/status/preview writes at 0; no half-enabled feature may ship (keep original rejection until complete).
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_oracle`; `cargo test --locked --offline -p kamino-agent-component-write-transaction --test position_machine --test public_surface`; `cargo test --locked --offline -p kamino-agent-host --test position_scope_wiring --test position_modes --test position_execute --test boundaries`

### T47 Offline acceptance preparation: true supplemental capture, four synthetic operations, replay, and manual smoke (R1–R19)
- Contract: no
- Depends on: T40, T46
- Files: fixtures/rpc/position-farm-mainnet/replay/*, fixtures/klend/position/scope/farm-cli/*, crates/host/cli/tests/{position_scope_cli,position_replay,position_docs,mainnet_smoke}.rs, README.md, docs/position-scope.md (or new docs/position-stale-farm.md)
- Done when: original T28/T29/T37/T38 historical originals are retained; supplemental true bytes and synthetic simulation responses are marked in separate partitions, real and synthetic never impersonate each other; additionally verify four feasible cases (original withdraw 1000, original target separate deposit 100, etc.; synthetic legal four operations), default and --simulate-only each succeed with exactly 1 simulate, exit0, simulated, submitted=false, digest/expiresAt/signature/nextAction null, warnings SimulationOnly, no preview, signer/send/status 0; early refusal 0 simulate exit1, simulation failure 1 simulate exit1, syntax error exit2; Scope/stale/Farm restricted plans with an old valid confirmation --execute from the official entry return ExecutionDisabled with zero effect; the ignored mainnet_smoke entry may explicitly select operation/amount, save real results and counts, and must explicitly check simulated/exit0/no signer/send/status, never substituting cargo exit0; docs list stale/Farm support scope, no Init, debt farm rejection, simulation-only, and unproven mainnet success.
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_replay --test position_scope_cli --test position_docs --test legacy_write_lock`; also `cargo fmt --all -- --check`, `cargo check --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --all-targets` all green.

### T48 Director independent acceptance and mainnet milestone (R16–R19)
- Contract: no
- Depends on: T47, chairman decision (approved)
- Files: Director-only plans/20261225T1140Z-position-management/{acceptance,amendments,README}.md, plans/README.md, Director de-identified evidence attachments (memory not committed to repo). No production or old vector changes.
- Done when: in outbound-blocked isolation rerun fmt/check/workspace all-targets/doc all green; record the three stale bits, four Scope facts, Farm diffs, inputs, versions, last RPC, actual state, and limits item by item; mainnet is manually run by the Director with KAMINO_RUN_MAINNET_SMOKE=1 as read-only unsigned simulation (public mainnet-beta, isolated empty HOME/XDG/TMPDIR, no signer/key, original four addresses, first use very small amounts: original withdraw-collateral 1000 collateral and separate deposit-collateral 100 liquidity; no execute/send/status), requiring at least one successful unsigned simulation for the same wallet/market/position/USDC target deposit or withdraw through a configured collateral Farm (err=null Passed, complete readback, report simulated exit0, zero signer/signature/send/status/preview, no confirmation credential, verify deposit/withdraw difference) before R19 is met and item 310 knowledge base may be unlocked; if in the live round stale is naturally 0, record it truthfully and prove historical stale offline; decide the remaining original four cases per live run; if the gate is not met, keep the knowledge base paused and never substitute borrow/repay/refresh/early refusal/offline success/read-only capture.
- Verify: in isolation `cargo fmt --all -- --check`, `cargo check --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --doc`; the Director's manual mainnet observation selects only the ignored `mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing` (explicitly set operation/amount and empty environment, no real keys). Save output per case in Director memory and record it in acceptance §9.
