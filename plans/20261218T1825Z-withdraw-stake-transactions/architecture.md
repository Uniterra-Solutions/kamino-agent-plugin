# Kamino Agent Plugin | KLend Obligation collateral deposit and withdraw transaction architecture (draft)

**Architecture Design Office proposal · 2026-12-18 · 20261218T1825Z-withdraw-stake-transactions**

This document is an unapproved design draft, stage `draft`. This round only delivers architecture; no transaction features implemented, main unchanged, version numbers unchanged.

## 1 Requirements basis and current state

The chairman clarified the main purpose through the chairman's office director:

> Support "collateral withdraw and collateral deposit for our wallet" — that is, Kamino Lending (KLend) obligation collateral deposit and collateral withdraw, not Earn vault withdraw, Farms stake, or Liquidity.

> "stake" per the chairman's clarification means collateral deposit, not Farms staking.

Chairman's new directions:

> 1) We can write an OpenSSL plugin so the secret key is encrypted and stored via OpenSSL; 2) allow the CLI to send transactions without reading keys.

The chairman finalized all options (2026-12-18, relayed through the office director):

| Item | Decision |
|---|---|
| Signer form | Independent local Signer Host + Unix domain socket; CLI/Host do not link OpenSSL or touch keys |
| Passphrase policy | Signer Host in-memory cached unlock; idle timeout/explicit lock, zeroize on lock and timeout; TTY/fd unlock entry |
| `initObligation` | Supported in P0: `deposit-collateral` creates a Vanilla `tag=0, id=0` obligation in the same transaction when target market has no wallet-owned obligation, then deposits; preview must explicitly show creation and rent, secondary confirmation required; never silently create |
| Withdraw input semantics | Collateral cToken base units + `--all`; preview also shows expected underlying liquidity floor and bounds |
| Mainnet real-write threshold | P0 allows only manual opt-in mainnet simulation (no signing, no sending); no P0 real mainnet writes |
| Hardware wallet | Signer protocol reserves provider field and error codes from P0 (design only) |

Current baseline: `~/kamino-agent-plugin` main `@ 671d222` (2026-12-18). Existing CLI has only read-only commands `bind`, `view`/`show`, `unbind`/`clear`, `query`/`positions`, plus optional `--json`, `--network`, `--config`, `--rpc-url`, `--portfolio-url`, `--metrics-url`. Existing five-layer workspace has 12 crates: kernel, data, components (task-contract, wallet-binding, positions-query, position-reconcile), plugins (portfolio, klend, metrics, rpc, store, terminal), host (cli). Existing official plans `plans/20261217T1514Z-wallet-positions` and `plans/20261218T1359Z-live-rpc-portfolio` define read-only behavior; this plan only adds KLend collateral write transaction capability, without changing approved content or existing R1–R8.

Current test wallet `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r` has two obligations:

| obligation | lending market |
|---|---|
| `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh` | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |
| `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw` | `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk` |

The design hardcodes no wallet, obligation, or market; the target is any bound wallet and its existing wallet-owned obligation, plus wallets with no obligation in the target market (`deposit-collateral` may legitimately create a new obligation). The addresses above are fixture/acceptance examples only (public addresses, not secret keys); the two existing-obligation examples take the no-new-obligation path, plus a no-obligation wallet automatic-creation case.

**This machine** has no real secret key, passphrase, signer, or transaction signing program; all key and signing design is a to-be-implemented contract, and tests may only generate test keys at runtime (never into version control or fixtures).

## 2 Official and source evidence

### 2.1 Research sources

- Repo `vendor/klend` snapshot (excluded from workspace/build; v1.28.1 reference interface, see `vendor/README.md`):
  - `programs/klend/src/lib.rs`, `handlers/handler_deposit_reserve_liquidity_and_obligation_collateral.rs`, `handlers/handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs`, `handlers/handler_init_obligation.rs`, `handlers/handler_refresh_obligation_farms_for_reserve.rs`
  - `lending_market/lending_checks.rs`, `lending_market/lending_operations.rs`, `lending_market/withdrawal_cap_operations.rs`
  - `state/obligation.rs`, `state/reserve.rs`, `state/lending_market.rs`, `state/types.rs`, `utils/macros.rs`, `utils/refresh_ix_utils.rs`
  - `libs/klend-interface/src/instructions/{deposit,withdraw,refresh,obligation}.rs`, `libs/klend-interface/src/helpers/{deposit,withdraw,common,info}.rs`, `libs/klend-interface/src/pda.rs`, `libs/klend-interface/src/util.rs`
- Official SDK source (checked 2026-12-18 `Kamino-Finance/klend-sdk` into local `/tmp/kamino-sdks`, not committed):
  - `src/idl/klend.json`, `src/classes/action.ts` (`buildDepositTxns`, `buildWithdrawTxns`, `getWithdrawCollateralAmount`, `getFarmAccountsForReserve`), `src/classes/actionTypes.ts`
- Official docs:
  - `https://docs.kamino.com/build/developers/borrow/operations/withdraw.md`, `build/developers/borrow/operations/deposit.md`, `build/developers/borrow/operations/borrow.md`
  - `https://docs.kamino.com/curators/markets/withdrawal-queue.md`, `learn/borrow/managing-a-loan.md`
- Kamino Transactions API (KTX) OpenAPI: `https://api.kamino.finance/ktx/documentation/json` (checked 2026-12-18) and doc pages `build/api-reference/borrow/actions/{deposit,withdraw}/klend-{deposit,withdraw}.md`.
- Local OpenSSL measurement: `OpenSSL 4.1.1 1 Dec 2026` (darwin64-arm64-cc); generated temporary Ed25519 test keys in `/tmp` temporary directories, verifying `genpkey -algorithm ED25519`, `pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -scrypt`, `pkey -pubout -outform DER`, `pkeyutl -sign -rawin` (64-byte signature), and `pkeyutl -verify -rawin` all work. The product never puts any test key or passphrase into version control.

### 2.2 KLend collateral deposit: actual instructions, accounts, and V1/V2 differences

Distinguish two easily confused instruction groups:

- `depositReserveLiquidity` (mints cToken to wallet only, no obligation) and `depositObligationCollateral` (deposits existing cToken into obligation) are separate two steps; this plan **does not use** this two-step combination.
- This plan uses combined instructions:
  - V1: `depositReserveLiquidityAndObligationCollateral(amount: liquidity_amount: u64)`
  - V2: `depositReserveLiquidityAndObligationCollateralV2(amount: liquidity_amount: u64)`

`vendor/klend` verification result:

| Item | V1 | V2 (**P0 canonical**) |
|---|---|---|
| Handler | `process_v1`: first `check_refresh_ixs!` verifies immediately preceding `refresh_reserve`, `refresh_obligation` in instruction sysvar (plus farm refresh before/after if reserve has farm), then calls `process_impl` | `process_v2`: calls `process_impl` with `&ctx.accounts.deposit_accounts`; afterwards `refresh_farms!` refreshes reserve collateral farm; **no** `check_refresh_ixs!` and does not rely on instruction sysvar position checks (still keeps that account in shared account struct) |
| Account differences | `DepositReserveLiquidityAndObligationCollateral` accounts; no farms program, no optional farm accounts | `deposit_accounts` same as V1; adds `farms_accounts: OptionalObligationFarmsAccounts { obligation_farm_user_state: Option<AccountLoader<UserState>>, reserve_farm_state: Option<AccountInfo> }` and `farms_program: Program<Farms>`; absent optional accounts use KLend program id placeholder (Anchor `optional_account` convention), `farms_program` fixed `FARMS_PROGRAM_ID` |
| args | `liquidity_amount: u64` | `liquidity_amount: u64` |
| Farm behavior | If reserve has collateral farm, caller provides preceding `refresh_obligation_farms_for_reserve` | Built-in `refresh_farms!`: if reserve `farm_collateral` non-default, requires two farm accounts, else `FarmAccountsMissing`; P0 fails closed immediately on any collateral farm (§2.5), no farm accounts passed |

**V2 account order** (verified against `libs/klend-interface/src/instructions/deposit.rs` and `handler_...` struct; T1 re-verifies with fixed vectors):

1. `owner` (signer, writable)
2. `obligation` (writable; `has_one = lending_market`, `has_one = owner`)
3. `lending_market` (readonly)
4. `lending_market_authority` (PDA `[b"lma", lending_market]`; readonly)
5. `reserve` (writable; `has_one = lending_market`)
6. `reserve_liquidity_mint` (readonly; `address = reserve.liquidity.mint_pubkey`)
7. `reserve_liquidity_supply` (writable; `address = reserve.liquidity.supply_vault`)
8. `reserve_collateral_mint` (writable; `address = reserve.collateral.mint_pubkey`)
9. `reserve_destination_deposit_collateral` (writable; `address = reserve.collateral.supply_vault`)
10. `user_source_liquidity` (writable; wallet SPL token account, mint = reserve liquidity mint, authority = owner)
11. `placeholder_user_destination_collateral` (optional, absent uses KLend program id placeholder; readonly)
12. `collateral_token_program` (`TOKEN_PROGRAM_ID`, readonly)
13. `liquidity_token_program` (reserve liquidity token program, Token or compatible Token-2022; readonly)
14. `instruction_sysvar_account` (SysvarInstructions, readonly)
15. `obligation_farm_user_state` (optional placeholder; unused in P0)
16. `reserve_farm_state` (optional placeholder; unused in P0)
17. `farms_program` (`FARMS_PROGRAM_ID`, readonly)

**Deposit handler behavior** (`handler_deposit_reserve_liquidity_and_obligation_collateral.rs` / `lending_operations.rs`):

1. `deposit_reserve_liquidity_and_obligation_collateral_checks`: `user_source_liquidity != reserve liquidity supply`; reserve status not Obsolete, version equals `PROGRAM_VERSION`, not emergency mode; Token-2022 allows only supported liquidity token extensions.
2. `refresh_reserve` (handler refreshes once first), accrues interest and updates reserve; `deposit_reserve_liquidity` then checks reserve not stale, `liquidity_amount != 0`; computes with `compute_depositable_amount_and_minted_collateral`:
   - `minted_collateral = floor(liquidity_amount × collateral_supply / total_liquidity)` (`collateral_exchange_rate().liquidity_to_collateral`).
   - `actual_liquidity_deposited = ceil(minted_collateral × total_liquidity / collateral_supply)` (`collateral_to_liquidity_ceil`), protocol uses `require_gte(liquidity_amount, actual_liquidity)` guaranteeing **actual ≤ requested**.
   - Checks `new_reserve_liquidity_supply = existing total supply + actual_liquidity ≤ reserve.config.deposit_limit`, else `DepositLimitExceeded`.
   - `sub_from_withdrawal_accum(&mut reserve.config.deposit_withdrawal_cap, actual_liquidity)`: deposit subtracts from that reserve's net withdrawal cap accumulator (time semantics in `withdrawal_cap_operations.rs`).
3. `deposit_obligation_collateral`: obligation must be refreshed in current slot (else `ObligationStale`); checks reserve `disable_usage_as_coll_outside_emode`/elevation group/max reserves as collateral etc.; `find_or_add_collateral_to_deposits` finds or adds deposit item (max 8 deposits, 5 borrows); adds collateral amount to obligation; `post_deposit_obligation_invariants` checks `NetValueRemainingTooSmall`, and if already has deposited value and new LTV worse than old → `WorseLtvBlocked`, plus other elevation group/obsolete reserve limits.
4. token transfer: transfers `actual_liquidity` from `user_source_liquidity` to `reserve_liquidity_supply`, and mints `minted_collateral` cToken directly to `reserve_destination_deposit_collateral` (reserve collateral supply vault; **does not** need user cToken ATA); `post_transfer_vault_balance_liquidity_reserve_checks` verifies vault balance matches reserve ledger.
5. `refresh_reserve` second update, returns `DepositLiquidityResult { liquidity_amount: actual, collateral_amount: minted }`.

**P0 deposit semantics**: CLI input `requested_liquidity_amount: u64`, unit is SPL token base units (not decimal text, not float). Preview must show requested, snapshot-computed actual deposited (≤ requested), exact minted collateral (cToken base units with cToken decimals), and conversion between them; rounding dust `requested - actual` stays in wallet, not transferred out. Preflight also checks reserve deposit limit, obligation deposit slots, reserve emergency/version, deposit disabled etc.; if snapshot reserve state changed by simulate time, simulation is authoritative; over bounds/inconsistency fails closed.

### 2.3 KLend collateral withdraw: actual instructions, accounts, and V1/V2 differences

Combined instructions:

- V1: `withdrawObligationCollateralAndRedeemReserveCollateral(collateral_amount: u64)`
- V2: `withdrawObligationCollateralAndRedeemReserveCollateralV2(collateral_amount: u64)` (**P0 canonical**)

V1/V2 differences symmetric to deposit: V1 uses `check_refresh_ixs!` to verify immediately preceding refresh reserve/obligation/farm in instruction sysvar; V2 wraps same `withdraw_accounts`, adds `farms_accounts` and `farms_program`, runs `refresh_farms!` after main instruction, no instruction-sysvar position check. V2 args still `collateral_amount: u64`.

**V2 account order** (per `libs/klend-interface/src/instructions/withdraw.rs`):

1. `owner` (signer, writable)
2. `obligation` (writable; `has_one = lending_market`, `has_one = owner`)
3. `lending_market` (readonly)
4. `lending_market_authority` (PDA; readonly)
5. `withdraw_reserve` (writable; `has_one = lending_market`)
6. `reserve_liquidity_mint` (readonly)
7. `reserve_source_collateral` (writable; `address = reserve.collateral.supply_vault`)
8. `reserve_collateral_mint` (writable; `address = reserve.collateral.mint_pubkey`)
9. `reserve_liquidity_supply` (writable; `address = reserve.liquidity.supply_vault`)
10. `user_destination_liquidity` (writable; wallet SPL token account, mint = reserve liquidity mint, authority = owner)
11. `placeholder_user_destination_collateral` (optional placeholder)
12. `collateral_token_program` (`TOKEN_PROGRAM_ID`, readonly)
13. `liquidity_token_program` (readonly)
14. `instruction_sysvar_account` (readonly)
15. `obligation_farm_user_state` (optional placeholder)
16. `reserve_farm_state` (optional placeholder)
17. `farms_program` (`FARMS_PROGRAM_ID`, readonly)

**Withdraw handler behavior** (`handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs` / `lending_operations.rs` / `state/reserve.rs`):

1. `withdraw_obligation_collateral_and_redeem_reserve_collateral_checks`: reserve not emergency, version matches; `user_destination_liquidity != reserve liquidity supply`; Token-2022 extension limits.
2. `withdraw_obligation_collateral` (`LtvMaxWithdrawalCheck::MaxLtv`):
   - `collateral_amount == 0` → `InvalidAmount`.
   - reserve/obligation must be refreshed in current slot (when borrows exist all price checks pass, else `ReserveStale`/`ObligationStale`); no deposit for that reserve → `ObligationCollateralEmpty`; obsolete reserve (`obligation.has_obsolete_reserves()` and target reserve Active) → `ObligationInObsoleteReserve`.
   - **No borrows**: `withdraw_amount = min(collateral_amount, deposited_amount)`; when `collateral_amount == u64::MAX` takes deposited amount.
   - **Has borrows**: checks against reserve max LTV/liquidation threshold and obligation `max_withdraw_value`; when `collateral_amount == u64::MAX` takes maximum withdrawable (floor ratio); explicit amount conservatively estimates value with `div_ceil(withdraw_amount / deposited_amount)`, over max → `WithdrawTooLarge`, zero → `MaximumWithdrawValueZero`; `withdraw_amount == 0` → `WithdrawTooSmall`.
   - Updates obligation, marks stale, `post_withdraw_obligation_invariants`: new collateral market value below min accepted net value → `NetValueRemainingTooSmall`; if still deposited value but total deposited value ≤ borrowed value or new LTV ≥ new unhealthy LTV → `LiabilitiesBiggerThanAssets` or `WorseLtvThanUnhealthyLtv`. Returns actual collateral deducted.
3. `redeem_reserve_collateral(reserve, withdraw_obligation_amount, clock, RedeemCollateralOptions::REGULAR)`:
   - `RedeemCollateralOptions::REGULAR = { add_amount_to_withdrawal_caps: true, use_withdraw_queue: false }`.
   - `collateral_exchange_rate().collateral_to_liquidity(collateral_amount)` **floor** yields `liquidity_amount = floor(collateral_amount × total_liquidity / collateral_supply)`.
   - `withdraw_freely_available(liquidity_amount)`: must be ≤ `reserve.freely_available_liquidity_amount() = reserve.liquidity.total_available_amount - queued_liquidity_amount()`; else `InsufficientLiquidity`. `queued_liquidity_amount = collateral_to_liquidity(reserve.withdraw_queue.queued_collateral_amount)`. **Does not** use `use_withdraw_queue=true`, i.e. no automatic enqueue or queued collateral usage.
   - `add_to_withdrawal_accum(&mut reserve.config.deposit_withdrawal_cap, liquidity_amount, timestamp)`: if cap interval enabled and `liquidity_amount > remaining_withdrawal_caps_amount` → `WithdrawalCapReached`.
   - burns reserve collateral ledger, `withdraw_reserve.last_update.mark_stale()`.
4. token transfer: burns cToken from `reserve_source_collateral`, transfers `liquidity_amount` from `reserve_liquidity_supply` to `user_destination_liquidity`; `post_transfer_vault_balance...` verifies.
5. **Obligation close**: handler returns `obligation.is_active_deposits_empty() && obligation.is_active_borrows_empty()`; if true calls `close_account_loader` closing obligation account (rent refunded to owner). P0 must warn `ObligationWillClose` in preview (if withdrawing all and no borrows) and record obligation closed in report; if user does not want close, must withdraw less collateral; if obligation still has borrows, health checks prevent emptying and error.

**P0 withdraw semantics**: handler primitive is `collateral_amount: u64` (cToken base units). This plan **default CLI input is also collateral cToken base units** (or `--all`); preview also shows collateral base units/decimals and snapshot-rate expected liquidity (floor) and bounds. Never uses `u64::MAX` as general CLI magic; `--all` is read by Host as obligation's `deposited_amount` for that reserve and passed as explicit `collateral_amount`; if health limits with borrows make withdrawing all fail, simulation reports `WithdrawTooLarge` etc. without signing. Whether to also support "specify withdrawal by liquidity token base units" is out of P0 (chairman chose option A; future separate case needs explicit conversion/rounding direction, no default).

### 2.4 Refresh instructions and account requirements

V2 handler refreshes reserve internally, but obligation `last_update` must still be refreshed in current slot first (`ObligationStale`), and official SDK helpers (`helpers/deposit.rs`, `helpers/withdraw.rs`) explicitly require supplying all obligation-involved reserves and building instructions in this order:

1. **ComputeBudget**: official SDK defaults `extraComputeBudget = 1_000_000` CU for deposit/withdraw; P0 plan includes compute budget instruction (exact limit locked by T1 with fixture/simulation, shown in preview).
2. **Optional ATA creation**: if withdraw's `user_destination_liquidity` ATA absent, prepend idempotent create-ATA instruction in same transaction (rent shown in preview and included in bounds); deposit's `user_source_liquidity` must exist with enough tokens (absent fails closed `SourceTokenAccountMissing`, never auto-creates an empty account to pretend deposit).
3. **Refresh every obligation-involved reserve**:
   - Collect union of active deposit reserves (in obligation order) and borrow reserves (in order); include target reserve if not already in the set.
   - Each `refresh_reserve` accounts (`libs/klend-interface/src/instructions/refresh.rs`): `reserve` (writable), `lending_market` (readonly), optional oracle accounts (pyth, switchboard price, switchboard twap, scope prices; absent uses KLend program id placeholder per `optional_account` convention, readonly). Must supply according to actual reserve oracle config.
   - SDK helper order: refresh other obligation reserves first, then target reserve, then refresh obligation.
4. **`refresh_obligation`** (`instructions/refresh.rs`, `helpers/common.rs`): accounts `lending_market` (readonly), `obligation` (writable), remaining accounts in order:
   - active deposit reserves (obligation deposit order, writable)
   - active borrow reserves (obligation borrow order, writable)
   - only when obligation has non-default `referrer`, one `referrer_token_state` PDA per borrow (`["referrer_acc", referrer, borrow_reserve]`, writable); per helper rules fee-taking reserve token states first in borrow order, zero protocol take rate padding after (T1 locked with vendor helper test vectors).
5. **Main V2 instruction** (§2.2/§2.3 account order).
6. All above in one transaction; if over 1,232 bytes, never auto-split into unconfirmed transactions; first try plan-specified verified LUT (v0 message); still over limit fails closed `TransactionTooLarge`, no signing.

### 2.5 Fail-closed conditions (P0)

All checked before signing or decided by simulation result; any condition returns fixed error, no signing, no sending, and never automatically performs substitute operations:

| Condition | Basis and decision | Error code (proposed) |
|---|---|---|
| obligation nonexistent | RPC `--obligation` account absent or layout mismatch/owner not KLend program | `ObligationNotFound` |
| obligation owner/market mismatch | `Obligation.owner != confirmed wallet` or `Obligation.lending_market != --market` | `ObligationOwnerMismatch`/`ObligationMarketMismatch` |
| reserve not in market | `Reserve.lending_market != --market` or reserve account owner not KLend program | `ReserveMarketMismatch`/`ReserveNotFound` |
| target market selection and creation rules | Specified `--obligation` must exist with correct owner/market; when omitted complete scan: 0 may create (deposit only), 1 uses, >1 requires `--obligation`; scan failure/truncation/missing slot never 0; withdraw never creates | `ObligationNotFound`/`ObligationOwnerMismatch`/`ObligationMarketMismatch`/`MultipleObligationsInMarket`/`ObligationDiscoveryIncomplete`/`ObligationInitUnsupportedForWithdraw` |
| new obligation failure | default Vanilla PDA occupied, `owner_user_metadata` corrupt, `initUserMetadata`/`initObligation` simulation failure, insufficient SOL for rent, transaction too large; same transaction atomically rolls back leaving no half-created account | `ObligationPdaOccupied`/`UserMetadataInvalid`/`InsufficientRentBalance`/`SimulationFailed`/`TransactionTooLarge` |
| reserve status/version/emergency | `check_reserve_status_and_version`, `check_reserve_emergency_mode`: obsolete, `ReserveDeprecated`, `ReserveEmergencyMode`; withdraw also checks cToken usage blocked | `ReserveObsolete`/`ReserveVersionMismatch`/`ReserveEmergencyMode` |
| deposit disabled/over limit | `DepositLimitExceeded`, `DepositDisabledOutsideElevationGroup`, `SameElevationGroupMismatch`, `MaxReservesAsCollateral` (8 deposits full) | corresponding fixed codes |
| deposit worsens LTV/value too small | `WorseLtvBlocked`, `NetValueRemainingTooSmall`, `ObligationStale`/`ReserveStale` | corresponding fixed codes |
| withdraw health/LTV invalid | `WithdrawTooLarge`, `WithdrawTooSmall`, `MaximumWithdrawValueZero`, `NetValueRemainingTooSmall`, `LiabilitiesBiggerThanAssets`, `WorseLtvThanUnhealthyLtv`, `ObligationCollateralEmpty`, `ObligationInObsoleteReserve`, `InconsistentElevationGroup`; preflight estimates projected LTV from refreshed obligation/reserve, simulation result is final criterion | `WithdrawWouldViolateHealth` (maps above errors) |
| reserve available liquidity insufficient or withdraw queue limit | withdraw `liquidity_amount > reserve.freely_available_liquidity_amount()` → `InsufficientLiquidity` (`freely_available = total_available - queued_liquidity`; `queued_liquidity` is `withdraw_queue.queued_collateral_amount` converted); when queued collateral or market queue flags make free liquidity insufficient, direct withdraw cannot be used; **no automatic enqueue**. If market queue enabled and direct path simulation fails, report `WithdrawQueueRequired`/`InsufficientLiquidity`. | `InsufficientLiquidity`/`WithdrawQueueRequired` |
| withdrawal cap reached | `deposit_withdrawal_cap` interval enabled and `remaining_withdrawal_caps_amount < liquidity_amount` → `WithdrawalCapReached` | `WithdrawalCapReached` |
| collateral currently staked in farm, not directly withdrawable | `reserve.farm_collateral != Pubkey::default()` or obligation's `farms_user_state` has active stake/needs V2 farm accounts; P0 does not handle farms, directly rejects. Never passes farm accounts, never `init_obligation_farms_for_reserve`, never unstake/harvest. | `CollateralStakedInFarm` |
| reserve/obligation stale, price unavailable, simulation err/log error | simulate `err != null` or `ReserveStale`/`ObligationStale`/oracle error/`FarmAccountsMissing` | `SimulationFailed` and fixed reasons |
| zero amount, overflow, over balance/deposited, blockhash expiry, quote over bounds | local arithmetic check/simulate/blockhash expiry | `InvalidAmount`, `AmountOutOfBounds`, `InsufficientAmount`, `BlockhashExpired`, `BoundsExceeded` |
| ATA absent | deposit source liquidity ATA absent (withdraw may use idempotent create-ATA; reject if creation cost over rent bound) | `SourceTokenAccountMissing`/`DestinationTokenAccountUnavailable` |

**Farm special note**: V2 requires `obligation_farm_user_state` and `reserve_farm_state` when reserve has collateral farm, and `refresh_farms!` after main instruction calls `set_stake_delegated` to update farm delegated stake (see `handler_refresh_obligation_farms_for_reserve.rs`). This is beyond P0 and changes farm state; therefore P0 directly fails closed `CollateralStakedInFarm` for any reserve with non-default `farm_collateral` or obligation farm active stake, never creating farm accounts or updating stake.

### 2.6 KTX boundary

KTX OpenAPI `/ktx/klend/deposit` and `/ktx/klend/withdraw` required fields are only `wallet`, `market`, `reserve`, `amount` (decimal text), **no obligation parameter**; `/ktx/klend/deposit` docs say deposit into a klend reserve, withdraw says withdraw from a klend reserve. Therefore:

- P0 **does not use KTX to build transactions**; never signs any KTX opaque base64. Official SDK local helpers (`helpers::deposit::deposit_to_obligation`, `helpers::withdraw::withdraw`) and vendor `klend-interface` are reference implementations for the canonical local builder.
- If future KTX adds an obligation parameter, KTX may only serve as a **decode-verification adapter**: Host first decodes the returned transaction into `TransactionPlan` with `solana-tx`, verifies program id, instruction discriminator, args, accounts, fee payer, signers, amount and amount unit item by item, and requires exact match with the local canonical plan; mismatch or unknown program/extra instruction rejects and never signs directly.
- KTX `amount` docs say "Amount of liquidity token" (decimal string, not lamports); different from local base-unit integer; P0 does not accept decimal text as signing amount source.

### 2.7 Obligation target selection and automatic creation (`initObligation`)

**Target selection rules (P0)**:

- `deposit-collateral` must provide `--market`, `--reserve`, `--liquidity-base-units`; `--wallet` or read-only binding provides wallet. `--obligation` optional, **only for specifying an existing obligation**; when the specified account does not exist return `ObligationNotFound` (never create a new obligation at its address; to create omit `--obligation` and let the market have no obligation).
- `withdraw-collateral` must provide `--market`, `--reserve`, `--collateral-base-units` or `--all`; `--obligation` optional; **never creates a new obligation**; rejects if no obligation.
- **Discovering existing obligations**: when `--obligation` omitted, `plugins/klend` performs complete `getProgramAccounts` scan by KLend program id and wallet owner/market filters (continuing existing live RPC complete response and context slot guarantees; filter offset decided by plugin private layout), decodes results into wallet-owned obligations in market:
  - **Complete scan with context slot, 0**: `deposit` may plan `CreateNew`; `withdraw` returns `ObligationNotFound`/`ObligationInitUnsupportedForWithdraw`.
  - **Exactly 1**: use that existing obligation (example wallet has one each in `7u3He…` and `Btu883…`, takes this path, **does not create a new obligation**).
  - **More than 1**: return `MultipleObligationsInMarket`, requiring `--obligation`; never guess by order, amount, or creation time.
  - **Scan failure, truncation, missing context slot, any account decode failure**: return `ObligationDiscoveryIncomplete`, **never treat as 0 and auto-create**.
- **P0 does not allow custom tag/id/seed**: CLI provides no `--obligation-id`, `--obligation-tag`, or arbitrary seed; new creation supports only Vanilla `tag=0, id=0, seed1=Pubkey::default(), seed2=Pubkey::default()`. If market already has existing obligation (including non-Vanilla or other id), never auto-create a second; multiple obligations select existing via `--obligation`. Creating extra obligations, custom id, or other tags are future P1/separate case.
- **PDA and seed rules** (`vendor/klend/libs/klend-interface/src/pda.rs`, `handler_init_obligation.rs`):
  - `user_metadata_pda = find_program_address([b"user_meta", owner], KLEND_PROGRAM_ID)`;
  - `obligation_pda = find_program_address([&[tag], &[id], owner, lending_market, seed1, seed2], KLEND_PROGRAM_ID)`; Vanilla: `tag=0, id=0, seed1=seed2=Pubkey::default()` (i.e. `11111111111111111111111111111111`, System Program id); handler `check_obligation_seeds` requires seed1/seed2 default for tag=0.
  - Before creation verify account read that obligation PDA absent; if occupied (account exists but not decodable expected role, or any existing account) return `ObligationPdaOccupied`, never overwrite or init.
  - Read `owner_user_metadata` PDA: if exists, verify KLend owner and decode, `owner == confirmed wallet`; corrupt/mismatch returns `UserMetadataInvalid`. If absent, plan creates `UserMetadata` first.
- **Rent and source**: fee payer/obligation owner both confirmed wallet (signer public key); rent paid by wallet SOL:
  - `owner_user_metadata` (if creation needed): account size `USER_METADATA_SIZE + 8 = 1032` bytes; `initUserMetadata` `user_lookup_table` passed `Pubkey::default()` (P0 creates no lookup table; handler only stores field, simulation confirms accepted).
  - `obligation` account: `OBLIGATION_SIZE + 8 = 3344` bytes.
  - Query minimum rent lamports via scripted/real RPC `getMinimumBalanceForRentExemption` (record slot and commitment), preview shows each rent, total, source wallet, and current SOL balance; query failure/rent unavailable fails closed `RentEstimateUnavailable` (never default 0); insufficient SOL checked by simulation/precheck returns `InsufficientRentBalance`, never auto top-up.
- **Same-transaction create + refresh + deposit instruction order (`deposit-collateral` `CreateNew` path)**: all must complete atomically in one transaction; any step failure rolls back whole transaction, leaving no half-created UserMetadata or obligation without collateral; **never split into "create then deposit" transactions**. If after adding all instructions v0 + ALT still exceeds 1,232 bytes, fail closed `TransactionTooLarge` (never sign partial transaction).
  1. `ComputeBudget` (official SDK deposit default 1,000,000 CU; T1/T4 lock).
  2. **`initUserMetadata` (only when owner_user_metadata PDA absent)**: args `user_lookup_table = Pubkey::default()`; accounts per `instructions/referrer.rs`: `owner` (signer), `fee_payer` (signer, writable; = owner), `user_metadata` PDA (writable), `referrer_user_metadata` optional placeholder (KLend program id), `rent` sysvar, `system_program`.
  3. **`initObligation`**: args `InitObligationArgs { tag: 0, id: 0 }`; accounts per `instructions/obligation.rs`: `obligation_owner` (signer), `fee_payer` (signer, writable; = owner), `obligation` PDA (writable, init), `lending_market` (readonly), `seed1_account` (`Pubkey::default()`), `seed2_account` (`Pubkey::default()`), `owner_user_metadata` (readonly; if created in prior step, same transaction new account), `rent` sysvar, `system_program`.
  4. **`refreshReserve`** (target reserve; new obligation has no other deposit/borrow reserves; optional oracle accounts per reserve config).
  5. **`refreshObligation`** (`lending_market` readonly, `obligation` writable; new obligation active deposits/borrows both 0, remaining accounts empty; `ObligationRemainingAccounts::parse` expects 0; SDK order still includes this instruction, T4 fixture confirms).
  6. **`depositReserveLiquidityAndObligationCollateralV2(liquidity_amount)`** (§2.2 account order; optional farm accounts placeholders, `farms_program=FARMS_PROGRAM_ID`).
- **Existing obligation path** does not include `initUserMetadata`/`initObligation`: per §2.4 refresh all obligation-involved reserves + target reserve, then `refreshObligation` (deposit/borrow reserves, referrer token states), then `deposit...V2`.
- **Preview/confirmation/report**: preview must have separate `ObligationAction = UseExisting{address} | CreateNew{pda, tag:0, id:0, create_user_metadata: bool}`, rent items (UserMetadata 1032 bytes, Obligation 3344 bytes, any ATA), SOL balance, instruction list summary, warnings `ObligationWillBeCreated`; confirmation digest includes obligation action, PDA, tag/id, rent bounds, create_user_metadata; any change from UseExisting to CreateNew or vice versa invalidates confirmation. Report records `obligationAction`, `createdObligation` (if any), `createdUserMetadata` (if any), rent lamports, slot; after success obligation is created with collateral; failure reports `Failed` and does not record created (on-chain atomically rolled back). Subsequent deposit/withdraw takes existing path (scan finds new obligation).
- **Failures and races**: if after preview and before send someone else/another transaction creates the same PDA or UserMetadata, simulation/execution fails, returns `SimulationFailed`/`ObligationPdaOccupied`/`UserMetadataInvalid`; never auto-rebuild or choose another id, new attempt requires new preview/confirmation. Creation and deposit are bound in one transaction; there is no result with only obligation created and no deposit.

## 3 Four elements

| Four elements | Content in this case | Who owns/advances state |
|---|---|---|
| Object | Read-only binding, `WriteIntent` (operation, wallet, network, market, obligation, reserve, amount and unit, bounds), target snapshot (obligation/reserve/token accounts/slot), `CollateralQuote` (deposit: requested/actual liquidity/minted collateral; withdraw: collateral/estimated liquidity/projected LTV), `TransactionPlan`, `UnsignedMessage`, `SignedTransaction`, `SimulationOutcome`, `WriteReport`, signer public key and socket config, keystore (only in Signer Host) | Pure data, never self-mutates; only host-injected task results and confirmation events produce new values |
| Operation | Validate intent, KLend account decode, owner/market/reserve association checks, exact fixed-point conversion and rounding (floor/ceil and bounds), build refresh/main V2 canonical plan, transaction compile/parse/size check, digest computation, signature verify, simulation result classification, confirmation state reduction, signer protocol encode/decode, OpenSSL key format parsing/decryption/signing error classification | Private pure functions producing answers only from input; no I/O, hidden clock, or key side effects |
| Task | Transaction authorization/confirmation task, execution task, Solana transaction compile task, KLend collateral plan task (deposit/withdraw), signer client task, openssl signer task (only Signer Host), tx-submit RPC task, terminal preview/confirm/output task | Each task holds only this run's progress, consumes operation answers and injected port results; timeout, retry, polling, backoff stay out of task state tables |
| Actor | **CLI Host** (`kamino-agent`): reads read-only binding, builds unsigned transactions, connects signer socket, sends transactions; **Signer Host** (independent `kamino-signer`): owns key path and OpenSSL, answers signatures; each is one actor | CLI Host advances this command via table-driven Host task state machines; Signer Host only handles signer protocol requests, never runs CLI commands, sends transactions, or changes binding; timing, retry, prompt time scheduled by each Host outside state tables |

Architectural meaning of "CLI does not read keys": **CLI Host process dependency graph, types, configuration, and binary contain no OpenSSL, key file path, or passphrase handling**; it holds only signer socket address and signer public key, hands unsigned message bytes to independent Signer Host, receives signature, verifies locally, then sends transaction. Signer key exists only briefly in Signer Host (OpenSSL EVP and in-memory cache) (§5).

## 4 Five-layer ownership

Keep existing five layers and dependency direction; new and modified locations below (T1 first creates compilable skeleton and shared declarations; later PRs fill implementations):

| Layer | Existing/new location | Owned and read declarations | Must not appear |
|---|---|---|---|
| kernel | Unchanged | Existing `machine!`, `data!` | Any KLend name, transaction instruction, key, network detail |
| data | `crates/data/shared` adds pure data: `WriteOperation::{DepositCollateral, WithdrawCollateral}`, `WriteIntent`, `AmountSpec::{LiquidityBaseUnits(u64), CollateralBaseUnits(u64), AllCollateral}`, `WriteTarget::{KlendObligation { market, obligation }, KlendReserve { reserve, liquidity_mint }}`, `ObligationResolution::{UseExisting { address }, CreateNew { pda, tag: u8, id: u8, create_user_metadata: bool }}`, `ObligationSnapshot`, `ReserveSnapshot`, `CollateralQuote`, `RentEstimate` (lamports, bytes, source slot), `FeeBound`, `SignerPublicKey`, `SignerSocketPath`, `SignerIdentity` (with provider), `TransactionPlan`, `InstructionPlan`, `AccountMetaPlan`, `UnsignedMessage`, `MessageDigest`, `SignatureBytes`, `SignedTransaction`, `SimulationOutcome`, `WriteReport`, `WriteStatus`, `WriteErrorCode`, `ConfirmationDigest`, `Preview`; `task-contract` adds `TaskKind` and `WriteAuthority` values | Behavior, I/O, OpenSSL types, key bytes, SDK types, socket calls, HTTP, file paths, KLend layout offsets |
| components | New `crates/components/write-transaction`: intent validation, preview/confirmation binding, execution policy (single sign, same-bytes resend, unknown no re-sign, bounds checks, terminal reduction) task state machines; reads data/task-contract and abstract task replies passed by Host | Only shared data/task declarations; advances via injected task handles; never names plugins or host; holds no keys or network clients | OpenSSL, key formats, filesystem, HTTP, RPC method, KLend program id, layout offset, account derivation, amount conversion details, retry and timing |
| plugins | Existing `klend`: extend obligation discovery, target selection, collateral transaction plan tasks (decode obligation/reserve, verify owner/market/association, detect zero/one/multiple obligations, derive Vanilla PDA/UserMetadata PDA, fixed-point quote, build canonical init/refresh/V2 plan, fail-closed prechecks; reuse existing layout/reads); `rpc` (keep read-only; provide complete obligation scan and rent query if needed); `store` (unchanged); `terminal` (add preview/confirmation input/`WriteReport` text and JSON projection, explicitly showing new obligation/rent). New: `solana-tx` (v0 message compile/ALT parse/transaction size/parse/digest); `tx-submit` (Solana JSON-RPC blockhash/simulate/sendTransaction/signatureStatuses/getMinimumBalanceForRentExemption); `signer-client` (Unix socket protocol client, sends only message bytes/gets signature, no OpenSSL, no unlock/lock control); `openssl-signer` (OpenSSL keystore read, EVP decrypt, unlocked Ed25519 key in-memory cache/lock/zeroize/sign; linked only by Signer Host) | Each reads only data/task-contract; plugins independent, no dependency on host or component implementations; never decide overall confirmation policy; never hold shared config write authority; never sign KTX opaque blob; CLI-facing plugins must not hold keys or passphrase | Host/other plugin implementations, component implementations, confirmation policy branches, plaintext keys, retry/wait states, placing secret key or passphrase in plugin public types |
| host | `crates/host/cli`: add `deposit-collateral`/`withdraw-collateral` command routing, two-phase preview/confirm, Signer client connection, tx-submit and klend plan plugin value assembly, Host out-of-table timeout/retry/backoff; read-only routing unchanged. New `crates/host/signer` (package `kamino-agent-host-signer`, binary `kamino-signer`): independent Signer Host owning signer config (sign socket, control socket, key path, public key, idle timeout owned by signer); provides `serve`/`unlock`/`lock`/`status` subcommands; accepts sign socket `GetIdentity`/`SignMessage` and control socket `Unlock`/`Lock`/`Status`; decrypts/caches unlocked key/zeroizes/audits via `openssl-signer` tasks; does not depend on `host/cli`, does not send transactions | Inject only by value via task declarations; CLI Host dependency tree must not contain `openssl-signer`, `openssl` crate, any key parser, or control socket client; Signer Host does not parse transaction intent, only signs Ed25519 message bytes; unlock state, idle timeout, lock managed by Signer Host process, not in CLI or component state machines; timing/waiting outside state tables | Business rules recomputed in host, direct plugin pure-function calls, sleep/retry states in state machines, any key or write-transaction setting in binding store, passphrase or secret key in command line/environment/logs/disk |

### 4.1 Shared declarations (T1 contract outputs)

- `TaskKind` additions (T1 finalized naming): `ValidateWriteIntent`, `ConfirmWriteIntent`, `DiscoverKlendObligations`, `ReadObligationTarget`, `PlanKlendObligationInit`, `PlanKlendDepositCollateral`, `PlanKlendWithdrawCollateral`, `CompileTransaction`, `SimulateTransaction`, `SignMessage`, `SubmitTransaction`, `CheckSignatureStatus`, `ProjectWriteOutput`.
- `WriteAuthority` adds `SignExactDigest` (only `openssl-signer` tasks), `ExternalTransactionBroadcast` (only `tx-submit` send tasks). Host still exclusively holds `HostExclusiveSharedWrite` for local binding writes; transaction sending is not local setting write and never enters binding store.
- `WriteReport` is the single output source; includes schemaVersion (T1 finalizes: reuse `cli-output/v1` command variant or standalone `tx-output/v1`, without breaking existing read-only schema), command, operation, wallet, network, market/obligation/reserve, mint/decimals, amount (base units integer + exact decimal + unit), quote (collateral/liquidity/bounds), `obligationAction` (existing/created, including created PDA, tag/id, whether user metadata created, rent lamports), previewDigest, signerPublicKey, status, signature (if signed), slot/confirmedAt/expiresAt, fee/rent, warnings, issues, nextAction. No field may contain secret key, passphrase, or key content.
- All new crates keep workspace version; no version bump.

### 4.2 Transaction plan and KTX boundary

Each KLend plan task delivers a **canonical `TransactionPlan`**: ordered `InstructionPlan` (program id, account metas, data bytes, signer flag, writable flag), required compute unit limit, LUT addresses to resolve, amount and quote bounds, account creation prerequisites, fee/rent estimates. The transaction plan is verifiable data, not a base64 blob.

- **Local builder preferred and sole P0 path**: build `ComputeBudget`, optional `initUserMetadata`/`initObligation` (for new obligation), optional ATA creation, refresh reserves, refresh obligation, main V2 instruction per §2.2–§2.4 and §2.7; all program ids, discriminators, account order, PDAs, args verified by fixed vectors/vendor interface.
- **KTX only as decode-verification adapter**: KTX klend deposit/withdraw currently has no obligation parameter, not used in P0; if integrating KTX in future, must decode to plan and compare with local canonical plan including obligation and all accounts; mismatch or unknown instruction rejects, never signs.
- **Transaction size/LUT**: after v0 message + ALT must be ≤ 1,232 bytes; over limit returns `TransactionTooLarge`, never auto-splits into multiple unconfirmed transactions; if prerequisite transactions needed, preview lists explicitly and also confirms, but P0 main operation is one transaction (no mandatory prerequisite; ATA creation may be included in same transaction; if single transaction over limit, reject, no split).
- **Compute/fee**: official SDK adds 1,000,000 CU compute budget instruction by default for deposit/withdraw; T1 locks instruction position/limit; fee/rent bounds constrained by confirmed `FeeBound`; over limit requires re-confirmation, estimate failure never defaults to 0.

### 4.3 Impact on existing read-only paths

- `bind`/`view`/`unbind`/`query` command tables, plugins, JSON/text output, and `store` completely unchanged; write tasks appear only in write command routes, and read-only commands must not connect signer, read signer config, create tx-submit, or load key plugins.
- Binding store schema adds no signer or key fields; `Binding` remains only a query target and does not grant signing authority. Write wallet is provided by `--wallet` or current read-only binding; signer public key must equal confirmed wallet; never auto-change binding.
- New data shapes are additive; existing `Observation`/`Report`/JSON schema unchanged; old queries remain `cli-output/v1`.
- Version numbers unchanged.

## 5 Signing and key security boundary (final: independent Signer Host + in-memory cached unlock)

Chairman selected: **Signer form is independent local Signer Host + Unix domain socket (option A)**; **passphrase policy is Signer Host in-memory cached unlock (option B)**; **hardware wallet P0 only reserves protocol provider field and error codes (unimplemented)**.

### 5.1 Threat model and assets

Assets to protect: (a) secret-key seed/unlocked Ed25519 key; (b) passphrase; (c) authorized signatures (prevent signing unconfirmed transactions); (d) transaction broadcast authority (prevent wrong/duplicate sends). Threats include same-user malicious programs reading readable files/memory/process list; CLI injected with unknown transactions or replaced; malicious RPC/KTX responses; leaks via shell history/environment/logs/errors/JSON; swap/core dump/backup/accidental repo storage; signer socket impersonated by another local user; replay of signing requests; memory attacks during unlock cache window.

"CLI does not read keys" is a **program and process boundary** proof: CLI Host process has no key file path, passphrase, OpenSSL dependency, or key-parsing types; keys appear only in Signer Host process and briefly in unlock client memory (passphrase)/control socket. Same-UID user processes that can read the encrypted key file can still attempt offline passphrase cracking; if they can read Signer Host process memory they can obtain the unlocked key during the unlock window; stronger isolation may use a separate OS user, hardware wallet, or dedicated signing host (future provider).

### 5.2 Keystore format and OpenSSL usage

Keystore read/write only by Signer Host/`openssl-signer`; CLI/Host never touches filename or content.

| Item | Design |
|---|---|
| Key type | Supports only **Ed25519** as required by Solana. Public address = Base58 of 32-byte Ed25519 public key, compatible with existing `WalletAddress`. RSA/EC/X25519/unencrypted secret keys not accepted for write signing. |
| File format | **PKCS#8 v1 encrypted PEM Ed25519**: header `-----BEGIN ENCRYPTED PRIVATE KEY-----`. Generated/encrypted with OpenSSL: `openssl genpkey -algorithm ED25519`, then `openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256` (optional `-scrypt` or PBKDF2 iterations; T1 locks minimum parameters and version matrix). Reject unencrypted `BEGIN PRIVATE KEY`, non-Ed25519 OID, multiple PEM blocks, truncated or non-PEM binary files. |
| Encryption parameters | Proposed default: PBES2 + PBKDF2-HMAC-SHA256 + AES-256-CBC, iterations at least 600,000 (T1 finalizes per target platform performance); or scrypt (OpenSSL `-scrypt`). Do not use legacy PEM without integrity, DES, RC4, MD5. Decryption failures return only fixed `WrongPassphrase` or `KeyUnreadable`, never auto-retry cracking; Signer Host limits failure count, rate, and cooldown (§5.3). |
| OpenSSL usage boundary | **`plugins/openssl-signer` uses OpenSSL EVP library inside Signer Host process** (Rust `openssl` crate or equivalent FFI; linked only by Signer Host, CLI/Host do not depend/link). On unlock: check PEM header is ENCRYPTED PRIVATE KEY, read PKCS#8 encrypted PEM with password callback (OpenSSL 3.x `PEM_read_bio_PrivateKey`/`OSSL_DECODER` equivalent API), obtain Ed25519 `EVP_PKEY`; derive public key via SPKI DER or OpenSSL EVP (`EVP_PKEY_get_raw_public_key`), verify equals Signer Host configured public key; sign complete message bytes with `EVP_DigestSignInit`/`EVP_DigestSign` (or equivalent one-shot Ed25519 raw sign API) without prehash, output 64-byte raw signature. OpenSSL CLI only for key generation/management or test verification, not signing path; never pass passphrase to any external process argv/env. At startup and before key parsing probe OpenSSL version and Ed25519/PKCS#8 capability, fail closed if unsupported (`OpenSslUnavailable`/`OpenSslUnsupported`). |
| Public key/config | Signer Host config (0600 in private directory) stores sign socket, control socket, key file path, `signer_public_key` (public data), idle timeout, OpenSSL path/version requirements. `GetIdentity` returns configured public key and provider even while locked; on unlock must verify decrypted public key equals configured value, else `SignerIdentityMismatch` and stay locked. |
| Passphrase entry and no persistence | Obtained only by Signer Host `kamino-signer unlock` entry: open user's controlling TTY (`/dev/tty`, echo off, restore termios after read) or read caller-inherited **numeric fd** (`--passphrase-fd <n>`, argument is only fd number, not passphrase; no passphrase string arg, no env var, no file, no shell history). Unlock client holds passphrase in zeroizing buffer, sends one `Unlock` frame over 0600 control socket (peer UID checked) to Signer Host; after Signer Host decrypts successfully both client and daemon immediately zeroize passphrase; never written to logs, errors, JSON, reports, or disk. |
| Memory and zeroization | Unlocked `EVP_PKEY` (and any borrowed key bytes) live only in Signer Host process memory; enable `mlock`/OpenSSL secure memory (best effort per platform, record if unavailable but never plaintext to disk), `setrlimit(RLIMIT_CORE, 0)` disables core dumps. On lock, idle timeout, SIGTERM/SIGINT, error exit immediately drop `EVP_PKEY` (`EVP_PKEY_free`) and overwrite passphrase, seed temporaries, derived buffers with `zeroize`/`OPENSSL_cleanse`; never clone to another process, pass to CLI, or write to disk. Swap cannot be fully prevented and is a known limit; docs warn about backup/swap/core risks. |
| File and directory permissions | Key file must be regular file (not symlink), owned by the user actually running Signer Host, mode 0600 (reject group/other bits; parent directory 0700); recommended hard link count 1; do not follow symlinks; create key atomically with 0600, reject overwrite; not in version control worktree (paths inside repo rejected by default unless explicit override); signer config file also 0600. |
| Failure handling | OpenSSL missing/version mismatch/capability probe failure/decryption failure/wrong passphrase/corrupt key/public key mismatch/signature length not 64/verification failure/unlock or request timeout/signal termination/socket permission or peer mismatch/invalid fd → fixed error codes, zero signature, clear cache, lock if needed; no panic, no unfiltered OpenSSL error details, no fallback to plaintext or environment keys. |
| Key lifecycle | Generated by `kamino-signer init` (or user with OpenSSL) as Ed25519 encrypted PKCS#8 PEM and public key config; secret key never written plaintext to disk. Importing existing Solana keypair JSON (if supported) must convert via memory pipe to PKCS#8 encrypted PEM without copying or temp-storing plaintext; rotation atomically replaces new file and records old public key audit, old key destroyed by user; tool never automatically transfers on-chain assets. |

**Local measurement evidence**: On OpenSSL 4.1.1, `genpkey -algorithm ED25519` produces 48-byte PKCS#8 DER (with 32-byte seed); `-scrypt` mode produces `ENCRYPTED PRIVATE KEY`; `pkey -pubout -outform DER` gives 44-byte SPKI (`302a300506032b6570032100` + 32-byte pubkey); `pkeyutl -sign -rawin` yields 64-byte signature and `-verify -rawin` prints `Signature Verified Successfully`. Other OpenSSL version matrices must be probed by T1; do not infer all platforms from one version.

### 5.3 Finalized signer form and cached unlock lifecycle

**Form (option A)**: CLI Host and Signer Host are two independent binaries/processes; Signer Host (`kamino-signer`, `kamino-agent-host-signer`) owns key file, passphrase entry, OpenSSL, unlock cache, audit; CLI Host (`kamino-agent`) holds only sign socket path, signer public key, and unsigned message, never links `openssl-signer`/OpenSSL, contains no key path or passphrase types. Other forms are threat-model comparisons (not implemented): B in-process plugin (holds key in same CLI process memory, OS cannot prove CLI did not read); C CLI spawns openssl subprocess each time (CLI holds key path/may handle passphrase, harder acceptance); D future hardware wallet/external signing provider (same signer protocol provider field, P0 reserves only).

**Unlock lifecycle (option B)**: Signer Host manages `Locked`/`Unlocked` with explicit state machine; below is contract, T3 tests with bounded-exhaustive and injectable timers.

| Stage/event | Behavior |
|---|---|
| Startup | `kamino-signer serve --socket <sign.sock> --control-socket <control.sock> --key <enc.pem> --public-key <base58> --idle-timeout <secs>` starts `Locked`; no passphrase read, no decrypt; `GetIdentity` returns public key, provider=openssl, network=mainnet-beta; `SignMessage` returns `SignerLocked`. |
| Unlock entry | Separate local `kamino-signer unlock --control-socket <path> [--passphrase-fd <n>]` (same Signer Host binary; **not** `kamino-agent` CLI); reads passphrase from `/dev/tty` without echo or inherited fd, sends one `Unlock` frame over control socket; Signer Host decrypts PKCS#8, verifies public key equals configured value, enters `Unlocked` on success; client and daemon then zeroize passphrase. Passphrase never through CLI Host, args/env/log/disk. |
| `Unlocked` | Caches unlocked Ed25519 `EVP_PKEY` (zeroizing/mlock best effort); records `unlocked_at`, `last_successful_sign_at`, `idle_deadline`; only **successful signature** (`SignMessage` validates and returns signature) updates `last_successful_sign_at`/resets idle timer; `GetIdentity`/`Status`/failed requests do not extend. |
| Idle timeout/lock | Default idle timeout 300 seconds (adjustable in signer config, T1 locks allowed range and ceiling; infinite disable not allowed); expiry triggers lock via Signer Host timer. Also supports `kamino-signer lock --control-socket <path>`, `SIGTERM`/`SIGINT` (must lock before process exit), and immediate lock on key file replacement/modification detection (inode/mtime/size change). Lock action: drop/`EVP_PKEY_free`, zeroize all key/passphrase/temporaries, clear idle deadline, return state `Locked`, record secret-free audit event (lock reason, time, digest without key); afterwards `SignMessage` returns `SignerLocked`, re-unlock required. |
| Failed unlock | Wrong passphrase/decryption failure stays `Locked`, zeroizes that passphrase and error buffers; accumulates failure count, exponential or fixed cooldown (e.g. after 5 attempts 30-second cooldown, T1 finalizes), audits; never echoes OpenSSL details; no auto-retry. |
| Process exit/crash | Normal exit locks first then exits; `RLIMIT_CORE=0` avoids core dump; after crash cache disappears with process, new process starts `Locked`; no unlocked state or key persisted. |
| Audit | Signer Host records `unlock`/`unlock_failed`/`locked(reason)`/`sign` (request id, digest, time, result) events without passphrase, secret key, or plaintext key bytes; may write stderr/signer log (0600, non-secret). |

**Cached unlock threat model (accepted trade-off)**: during `Unlocked`, the unlocked key is in Signer Host memory; a same-UID malicious program that can ptrace/read process memory can obtain it; idle timeout, explicit lock, disabled core dumps, and zeroization on exit only shorten the exposure window and are not equivalent to re-entering passphrase per signature or hardware wallet. Passphrase briefly appears in unlock client and control socket (same UID, 0600 socket, peer UID check) and zeroizes after unlock; CLI Host process never holds key or passphrase. For stronger isolation, run Signer Host as separate OS user (file permissions and worker isolation) or use hardware provider in future. This plan accepts the trade-off and documents it; no longer pending.

### 5.4 Signer protocol and provability of "CLI does not read keys"

- **Two Unix sockets, both in 0700 user-private directory, socket files 0600, peer UID checked on accept; no TCP, no network listener**:
  - **sign socket** (used by `kamino-agent` CLI `signer-client`): accepts only `GetIdentity` and `SignMessage`.
    - `GetIdentity`: no params; returns `protocol_version`, `scheme=ed25519`, `signer_public_key` (Base58/32 bytes), `network_supported=[mainnet-beta]`, `provider` (P0 `openssl`; protocol reserves `hardware`, unimplemented provider returns `SignerProviderUnsupported`/`HardwareSignerUnavailable`), `state` (locked/unlocked, does not affect public identity).
    - `SignMessage`: `request_id`, `message_bytes` (complete unsigned message serialized bytes, base64; length cap, never transaction blob or arbitrary file path), `message_sha256`, `network=mainnet-beta`, `context` (operation class/public summary of confirmation digest). Signer does not parse Solana transactions, only verifies message length, network, digest match, and currently `Unlocked`; returns `signature` or fixed errors (including `SignerLocked`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`). Provides no "sign arbitrary file/hash/text" or secret-key export.
  - **control socket** (used only by `kamino-signer unlock`/`lock`/`status`, **CLI Host/`signer-client` never connects, types absent**): `Unlock { passphrase }`, `Lock`, `Status`; frame size/timeout limits; passphrase sent briefly only in `Unlock` frame, immediately zeroized at both ends; no remote network.
- **CLI Host acceptance boundary**:
  1. **Compile-time dependency tree/symbol check**: `cargo tree -p kamino-agent-host` and its binary must not contain `openssl-signer`, `openssl`, any key parser/PEM library, or control client; `kamino-agent` binary must not contain `PRIVATE KEY`, `pkeyutl`, `genpkey`, `passphrase`, `Unlock` handling symbols (test/CI scan).
  2. **Type and source scan**: Host/`signer-client`/`terminal` types have no secret key, passphrase, or keystore path fields; source forbids strings/APIs; `compile_fail` proves key types cannot be imported from CLI crates; `signer-client` does not depend on control protocol types.
  3. **Protocol tests**: fake signer server asserts CLI requests contain only message bytes, digest, network, request ID, no file paths, secret keys, or passphrase; CLI verifies Ed25519 signature locally before assembling/sending; `SignerLocked` etc. mapped correctly.
  4. **Actor tests**: integration test starts independent `kamino-signer` process (dynamically generated test keys and passphrase), confirms only signer process opens key file and CLI process connects only to sign socket; on supported CI platforms use `strace`/`fs_usage` syscall tracing (optional opt-in e2e) to verify CLI process `open/openat` list excludes key file and signer config; without syscall tools at least OS permission isolation (signer runs as another OS user, CLI lacks read access to key directory) as acceptance option.
  5. **Secret hygiene tests**: scan CLI args, env, config, logs, stdout/stderr (including JSON/errors), binding file, test output that test passphrase and secret-key seed never appear; test keys generated only at runtime in private temp dirs and deleted after.
  6. **Cache lifecycle tests**: Signer Host with injectable timer tests unlock→sign→idle timeout→locked→reject sign, explicit lock, SIGTERM, failure count limit, wrong passphrase, key replacement, public-key mismatch; zeroize buffer unit tests; after lock no key can sign; audit has no secrets.
- **CLI sends transaction**: after receiving signature, CLI assembles signed transaction with `solana-tx`, verifies signature matches confirmed wallet, then gives to `tx-submit` `sendTransaction`; signature bytes are public data and may appear in report signature field, but key never leaves Signer Host.
- **Signer Host does not depend on CLI Host**: `crates/host/signer` depends only on data, task-contract, kernel, `plugins/openssl-signer`; not `host/cli`, terminal, `plugins/klend`; `kamino-signer` does not run `query`, does not connect Portfolio/KTX/KLend, does not change binding.

## 6 Transaction flow and state machines

### 6.1 End-to-end order

```mermaid
sequenceDiagram
  participant U as User
  participant C as CLI Host
  participant K as KLend plugin
  participant S as Signer Host (Unix socket)
  participant R as Solana RPC
  C->>K: Read & validate target (wallet/market/obligation/reserve)
  R-->>C: KLend accounts (obligation, reserves, token accounts, slot)
  C->>K: Build deposit/withdraw plan + quote/rounding
  K-->>C: canonical TransactionPlan + quote/bounds + fail-closed checks
  C->>C: Preview / immutable intent + confirmation digest
  U->>C: Explicit secondary confirmation (binds digest)
  C->>C: Build versioned message (fresh blockhash, compute, optional ATA)
  C->>R: simulateTransaction (unsigned, sigVerify=false)
  R-->>C: simulation outcome (err/logs/units) + fee/rent
  alt Simulation failed, health/liquidity/queue/cap/farm invalid, or over bounds
    C-->>U: Reject (unsigned, unsent)
  else Signable
    C->>S: GetIdentity / SignMessage(exact unsigned message bytes)
    U->>S: passphrase / signer-side confirmation (per policy)
    S-->>C: signature + signer public key
    C->>C: verify signature == confirmed wallet, assemble frozen signed tx
    C->>R: sendTransaction(signed bytes, signature)
    R-->>C: signature / already processed / error
    C->>R: getSignatureStatuses until terminal or timeout
    C-->>U: WriteReport (confirmed/failed/unknown + signature)
  end
```

Key order points:

1. **Read on-chain state before quoting**: KLend plugin builds plan and quote from current obligation/reserve/token accounts (recording slot); never builds a signable transaction from stale Portfolio snapshots. `deposit-collateral` without `--obligation` first does complete wallet-owned obligation scan (§2.7): 0 and complete proof → plan `CreateNew`; 1 → `UseExisting`; >1 requires `--obligation`; incomplete scan rejects. Read failure, missing account, or slot inconsistency reports gap, no signing; **never creates any obligation without confirmation**.
2. **Preview then confirm, then build/simulate, then sign**: preview shows target, obligation action (existing or create new + PDA/tag=0/id=0/create UserMetadata), exact base-unit amount, deposit requested/actual/minted collateral or withdraw collateral/expected liquidity, bounds, rent (UserMetadata 1032 bytes/Obligation 3344 bytes/ATA) and fee cap, instruction list (including initUserMetadata/initObligation order), obligation close warning, health risk. Confirmation binds **immutable intent, target, obligation action and PDA/tag/id, create_user_metadata, amount, recipient, fee cap, rent cap, quote bounds, policy version**; build/simulate may obtain new blockhash and equivalent accounts, but re-verifies transaction still within confirmed bounds. Any substantive field change (target, market, obligation, existing↔create, tag/id, PDA, UserMetadata creation decision, reserve, mint, amount, recipient, signer, extra instruction, fee/rent over cap, quote over bounds, obligation close) invalidates confirmation and requires re-preview/confirm.
3. **Simulation before signing**: `simulateTransaction` runs on unsigned message (`sigVerify:false`, `replaceRecentBlockhash:false`, explicit commitment), saving err/logs/units/accounts. Any fail-closed condition (§2.5) or simulation err → no signing, no sending. Call signer only after simulation succeeds.
4. **Sign once**: signed transaction bytes frozen; no bytes change after signing. Host compares signer public key with confirmed wallet; failure does not send. To avoid blockhash expiry while waiting for passphrase/signer confirmation, Signer Host should respond within a short time limit; if expired before signing (no signature produced and nothing broadcast), Host may refetch blockhash, rebuild, and re-simulate within the same confirmed intent bounds; if blockhash expired after signing and before any send, must not send or re-sign, report `ExpiredBeforeBroadcast`, new attempt requires new confirmation.
5. **After sending only resend same signed bytes**: see §6.3.
6. **Time and waiting outside Host state table**: RPC timeouts, retries, backoff, confirmation polling are Host scheduling outside the state table, not in component state machines; state machines accept discrete events only, exhaustively testable under virtual clock.

### 6.2 Confirmation binding and immutable target

- `WriteIntent` freezes: `command`, `operation` (DepositCollateral/WithdrawCollateral), `network` (mainnet-beta only), `wallet` (target wallet equal signer public key), `market`, `obligation` (existing address or CreateNew PDA), `obligation_resolution` (UseExisting/CreateNew{tag=0,id=0,create_user_metadata}), `reserve`, `liquidity_mint`, `amount`, `fee_bound`/`rent_bound`/`quote_bounds`, `policy_version`, `confirmation_nonce`. Target accounts cannot be replaced by later RPC replies once bound; plugin may only verify or report mismatch.
- `Preview` fields (text and JSON same source): wallet/network, operation, market/obligation action (existing or will-create + PDA/tag/id/create_user_metadata), reserve, owner verification result, mint/symbol/decimals, input amount (base units + exact decimal + unit), deposit requested/actual liquidity (≤ requested)/minted collateral (exact)/rounding dust; withdraw collateral/expected liquidity (floor)/bounds, current/projected LTV/health (if computable), rent items and total (UserMetadata/Obligation/ATA if created), SOL balance, estimated fee/compute units/compute limit, instruction summary (initUserMetadata/initObligation/refresh/main), warnings (irreversible, obligation will be created or closed with rent refund, lending health, reserve queue/cap/farm risk, unknown quote), policy, confirmation digest.
- `ConfirmationDigest = SHA-256(version || canonical(intent fields) || canonical(bounds) || signer_pubkey || policy_version)` (fixed field order, explicit length prefixes, T1 finalizes); confirmation input must match digest (TTY mode requires entering consent phrase or full digest; non-TTY/JSON requires second-phase `--confirm-digest <hex>`; no `--yes` default pass). Digest is public summary only, no key.
- Host does not persist confirmation state to cross-process files; each execution re-creates and verifies digest; when two phases run separately, second phase rebuilds the same intent/bounds and compares digest; any difference requires re-preview.
- **Unknown/unconfirmable results**: if signed or sent but cannot confirm on-chain, report `Unknown`/`Unconfirmed`, show signature (if any) and lookup method; never auto re-sign with new blockhash; new attempt needs new intent/new confirmation (new attempt), report marks previous signature.

### 6.3 Post-sign idempotency, resend, and failure table

Solana transactions use signature as identity; resending the same signed bytes does not create a second valid transaction; rebuilding with new blockhash and re-signing creates a different signature with duplicate-execution risk (this case can double-inject or withdraw collateral).

| Scenario | Event | State/action | Forbidden |
|---|---|---|---|
| Any pre-send failure (read, confirm, fail-closed, build, simulate, signer reject) | failure events | `Refused`/`FailedBeforeSignature`; no sign or no send; only unsigned plan, no on-chain effect | Must not skip simulation or confirmation; no fallback default key |
| Signature verification fails or public key mismatches after signer returns | `SignatureInvalid` | `SigningFailed`; no send | Must not record signature in report as success; must not retry same request infinitely |
| `sendTransaction` succeeds returning signature | `Submitted` | Enter `Submitted`/`Confirming`, save frozen signed bytes, signature, blockhash expiry | Must not rebuild transaction |
| `sendTransaction` returns duplicate/already processed/signature exists | `DuplicateAccepted` | Treat same signature accepted, query status; not a new send | Must not re-sign new signature |
| RPC timeout/connection reset/429/5xx/no response (after send) | `Ambiguous` | `SubmittedUnknown`; first query `getSignatureStatuses`; if unseen and blockhash not expired, Host may resend **same signed bytes** in schedule (bounded count); if blockhash expired and no on-chain record → `Expired`/`Unknown` | Must not change blockhash/re-sign/rebuild/auto-switch to another RPC endpoint |
| Status found `processed`/`confirmed`/`finalized` | `StatusFound` | Advance per commitment; `finalized` marks final (if policy accepts confirmed may mark confirmed noting not finalized); save slot | Must not treat already confirmed as failed because polling timed out |
| RPC returns transaction error (preflight or confirmation failure) | `TransactionFailed` | `Failed`; record error and signature (if broadcast); user may decide new attempt | Must not auto-rebuild new transaction retry (duplicate inject/withdraw risk) |
| Blockhash expired and signature never seen on-chain | `Expired` | `NotConfirmed` (not claim failed or success); note may have been dropped; new attempt requires new confirmation | Must not auto re-sign |
| Blockhash expired after signing before sending | `ExpiredBeforeBroadcast` | `NotConfirmed`; signed bytes discarded, not sent | Must not send expired signed transaction or auto re-sign |
| Obligation will close | simulation shows close, preview warns; after success obligation account absent, rent refunded | Report `ObligationClosed` and rent change; next deposit takes auto-create path (if market has zero obligations and confirmed) | Must not silently close without preview warning; must not promise rent refund as profit |
| New obligation fails/rolls back | simulation failure, PDA occupied, UserMetadata corrupt, insufficient rent, transaction too large, or execution failure | `FailedBeforeSignature`/`Failed`; whole transaction atomically rolls back, no partial UserMetadata/obligation; report does not record created; new attempt requires new preview/confirmation | Must not split into create-then-deposit transactions; must not auto-switch id/tag or silently create |
| New obligation succeeds | same-transaction initUserMetadata (if needed) + initObligation + refresh + deposit confirmed | `Confirmed`; report `obligationAction=created`, PDA, tag/id, `createdUserMetadata`, rent lamports, slot; subsequent query finds obligation | Must not omit creation/rent in report or mask creation as existing |

`Confirmed` definition: trusted RPC returns `confirmed`/`finalized` status without error for that signature; `Failed` needs on-chain/simulation proof. All uncertainty fails closed, never guessed from timeout.

### 6.4 Component state machines (table-driven)

New `components/write-transaction` has at least two task state machines (T1 declares with `machine!` and does bounded-exhaustive; event names per T1 contract):

**Authorization/confirmation task**:

| Stage | Accepted event → destination |
|---|---|
| `Draft` | `IntentValid` → `Previewed`; `Rejected` (bad input/unsupported/non-mainnet/amount out of bounds/obligation mismatch) → `Refused`; `TargetRead { accounts, slot }` failure → `Failed` |
| `Previewed` | `Confirmed { digest }` matches → `Confirmed`; `Declined`/`Expired`/`DigestMismatch` → `Cancelled`/`NeedsPreview`; `TargetMismatch`/`StateChanged`/`BoundsExceeded` → `NeedsPreview` or `Failed` |
| `Confirmed` | Hand to execution task; `PlanChangedWithinBounds` → stay `Confirmed` (recompile but policy-validated); `PlanChangedOutsideBounds` → `NeedsPreview`; terminal states accept no further confirmation |

**Execution task**:

| Stage | Accepted event → destination |
|---|---|
| `Ready` | `PlanCompiled` → `Simulating`; `CompileFailed` → `FailedBeforeSignature` |
| `Simulating` | `SimulationPassed` → `AwaitingSignature`; `SimulationRejected` → `FailedBeforeSignature`; `SimulationChangedOutsideBounds` → `NeedsPreview` |
| `AwaitingSignature` | `IdentityMismatch` → `FailedBeforeSignature`; `SignatureReceived { sig, pubkey }` → after verification `Signed`; `SignerRejected`/`SignerUnavailable` → `FailedBeforeSignature` |
| `Signed` | `SubmitAccepted { signature }` → `Submitted`; `SubmitRejected` (explicit preflight/RPC rejection and not broadcast) → `FailedBeforeBroadcast`; `SubmitAmbiguous` → `SubmittedUnknown`; verification failure rejected before event; `ExpiredBeforeBroadcast` → `NotConfirmed` |
| `Submitted` | `StatusConfirmed { slot }` → `Confirmed`; `StatusFailed` → `Failed`; `StatusAbsent`/`PollTimeout` → `SubmittedUnknown`; `DuplicateAccepted` → stay `Submitted` and query status |
| `SubmittedUnknown` | `StatusFound` → `Confirmed`/`Failed`; `ResendSameBytes` (Host scheduled) → `Submitted`; `ExpiredWithoutStatus` → `NotConfirmed`; `StatusAbsent` stays `SubmittedUnknown`; `SignAgain` event not allowed |
| Terminal `Confirmed`/`Failed`/`FailedBeforeSignature`/`FailedBeforeBroadcast`/`NotConfirmed` | No further advance; new attempt starts new request new state |

**Invariants**: one execution state machine accepts `SignatureReceived` at most once (single-use); `SubmittedUnknown`/`Signed` must not return to `AwaitingSignature`/`Simulating`; any `SignAgain` event is a missing cell; any state receiving out-of-stage events stays unchanged and records contract error (no key writes, no transactions, no input echo). Confirmation digest and signer public key immutable after `Confirmed`. `CreateNew` confirmation digest includes obligation PDA/tag/id/create_user_metadata/rent bounds; if intent changes existing→create or vice versa after confirmation, old digest must be rejected.

**Signer Host unlock state machine** (§5.3): `Locked` accepts only `UnlockOk` → `Unlocked`; `Unlocked` accepts `SignMessage` (validates, signs, refreshes idle), `Lock`/`IdleTimeout`/`ProcessEnd`/`KeyFileChanged` → `Locked`; `Locked` `SignMessage` → `SignerLocked` unchanged state; failed unlock stays `Locked` and counts; `Unlocked` has no re-unlock/key-change bypass. Signer Host idle timeout triggered outside table by process timer as discrete `IdleTimeout` event.

### 6.5 Terminal confirmation and output

- Interactive TTY: first show full preview (exact values untruncated; JSON mode prompt to stderr/separate stream), require entering confirmation phrase or digest before signing; Enter/blank cannot pass by default.
- Non-interactive/JSON: write commands use two phases: phase one (preview) only reads on-chain state and signer identity, outputs preview JSON (including digest) and ends without signing or sending; phase two with `--confirm-digest <digest>` re-verifies intent/bounds/digest before signing/sending. stdout outputs only one JSON document, prompts/errors on stderr; non-zero exit code on error.
- Text and JSON both project from the same `WriteReport`; status, amount, signature, slot, error, next action consistent; no ANSI control or terminal width breaks exact values.

## 7 Report format and safe errors

`WriteReport` (conceptual fields, T1 finalizes JSON schema version; recommended reuse `cli-output/v1` command variant or a new version not breaking old queries):

| Field | Content |
|---|---|
| `schemaVersion` / `command` / `operation` | Format version; `deposit-collateral`/`withdraw-collateral`; operation class |
| `wallet` / `network` / `signerPublicKey` | Confirmed target wallet (Base58), `mainnet-beta`, signer-returned public key (must equal) |
| `target` | market, obligation (existing or created), reserve, mint, decimals, slot/snapshot, obligation owner verification |
| `obligationAction` | `existing`/`created`; created also includes obligation PDA, tag=0/id=0, `createdUserMetadata` bool, rent lamports (UserMetadata 1032 bytes/Obligation 3344 bytes), rent source wallet |
| `amount` | base units integer string + exact decimal string + unit (liquidity token or collateral cToken); deposit also lists requested vs actual vs minted collateral; withdraw also lists collateral vs expected liquidity (floor) and bounds |
| `previewDigest` / `attempt` | Confirmation digest; attempt number (increments only on new confirmation) |
| `status` | Fixed enum such as `preview`/`confirmed`/`failed`/`not_confirmed`/`unknown`/`refused`/`needs_preview`/`simulation_failed` |
| `signature` / `slot` / `confirmedAt` / `expiresAt` | Signature (public), confirmation slot/time, estimated blockhash expiry; absent when unsigned, never fake |
| `fee` / `rent` / `quote` | Estimated and actual (only when known); bounds, units, source, unknown reason, obligation creation rent, obligation close and rent refund |
| `warnings` / `issues` / `nextAction` | Irreversible, obligation will be created or closed, LTV/health risk, queue/cap/farm rejection reason, unverified items and explicit next step; errors use fixed `WriteErrorCode`, never echo raw sensitive input |

Safe error codes (fixed, test-assertable): `UnsupportedOperation`, `UnsupportedNetwork`, `InvalidAmount`, `AmountOutOfBounds`, `InsufficientAmount`, `ObligationNotFound`, `ObligationOwnerMismatch`, `ObligationMarketMismatch`, `ReserveNotFound`, `ReserveMarketMismatch`, `ObligationInitUnsupported`, `ObligationInitUnsupportedForWithdraw`, `MultipleObligationsInMarket`, `ObligationDiscoveryIncomplete`, `ObligationPdaOccupied`, `UserMetadataInvalid`, `RentEstimateUnavailable`, `InsufficientRentBalance`, `ObligationStale`, `ReserveStale`, `ReserveObsolete`, `ReserveVersionMismatch`, `ReserveEmergencyMode`, `SourceTokenAccountMissing`, `DestinationTokenAccountUnavailable`, `DepositLimitExceeded`, `WorseLtvBlocked`, `WithdrawWouldViolateHealth`, `InsufficientLiquidity`, `WithdrawQueueRequired`, `WithdrawalCapReached`, `CollateralStakedInFarm`, `SimulationFailed`, `TransactionTooLarge`, `BlockhashExpired`, `ExpiredBeforeBroadcast`, `BoundsExceeded`, `SignerUnavailable`, `SignerIdentityMismatch`, `SignerDenied`, `SignerLocked`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`, `UnlockFailed`, `TooManyUnlockAttempts`, `WrongPassphrase`, `KeyUnreadable`, `KeyPermissionRejected`, `OpenSslUnavailable`, `OpenSslUnsupported`, `ConfirmationRequired`, `ConfirmationDigestMismatch`, `ConfirmationExpired`, `SubmitRejected`, `SubmitUnknown`, `NotConfirmed`, `ObligationClosed` (report event). Error strings must not contain passphrase, secret key hex/base58, raw keypair JSON, unfiltered OpenSSL stderr, or sensitive input raw text.

## 8 Test and acceptance strategy

Per the 2026-12-16 chairman test method: default tests must not use sleep/real clock/polling/real timeouts as correctness oracles; real network, real keys, and mainnet are only independent opt-in measurements or manual verification. Layer proofs:

| Location | Test method and oracle source |
|---|---|
| data | Constructor rejection (invalid address, zero/overflow amount, unknown enum, overlong message); serialization roundtrip; `compile_fail` prevents internal type leakage. |
| components `write-transaction` | Table exhaustively covers intent validation, confirmation digest mutation (change market/obligation/reserve/mint/amount/signer/bounds/policy version/expiry), all reachable state boundaries and missing cells (bounded exhaustive, merging equivalent states but keeping failing event sequences), single-sign and no-re-sign invariants; driven by scripted task replies, virtual clock outside state machines. |
| plugins `solana-tx` | Transaction serialize/deserialize vectors (legacy/v0/ALT, canonical ordering, size limit 1,232, short signature, unknown program rejection, account meta validation, digest); fixed account data verifies program id/discriminator/account order/PDA. |
| plugins `klend` (collateral extension) | Fixed/recorded public KLend account data replay + hand vectors: existing deposit/withdraw plans for the two example obligations (with/without borrows, target reserve in/not in obligation deposits, referrer yes/no, oracle accounts, referrer token state padding); account scan finds 0/1/multiple obligations, scan failure/truncation/missing slot, `--obligation` nonexistent/owner/market error, PDA occupied, UserMetadata exists/nonexistent/corrupt; no-obligation wallet new plan (`initUserMetadata` + `initObligation` + `refreshReserve` + `refreshObligation` (empty remaining) + `deposit V2` order, accounts, args tag=0/id=0/seed default, rent 1032/3344 bytes, atomicity, over-size/LUT); deposit rounding vectors (requested → minted collateral floor → actual liquidity ceil ≤ requested, including dust, zero, u64 bounds); withdraw rounding (collateral → liquidity floor); deposit limit, withdraw health/LTV/max withdraw, `InsufficientLiquidity`, `WithdrawCapReached`, `CollateralStakedInFarm`, obligation close condition; transaction size over limit/LUT; fault injection no network. |
| plugins `signer-client` / `openssl-signer` / `host/signer` | Fake socket server verifies protocol frames, error codes, timeout, malicious frame, peer UID check (where platform testable); unlock/lock/status control socket and sign socket separation (CLI-facing types exclude control); openssl signer tests generate Ed25519 encrypted PKCS#8 test keys and random passphrases at runtime in temp directories (not repo/fixtures), verifying encrypt/decrypt/wrong passphrase/permission rejection/symlink rejection/zeroization/EVP sign and verify; unlock→sign→idle timeout→locked→`SignerLocked`, explicit lock, SIGTERM, failure count limit, key replacement, public-key mismatch; OpenSSL missing/version probe failure simulated via injected port or alternate library, fail closed; provider enum reserved hardware and error code roundtrip. **Never uses real keys, real passphrases, OS keychain, or commits any secret-key vector.** |
| plugins `tx-submit` | Injected `SolanaRpcTransport`, scripted replies test blockhash/simulate success/failure/send accepted/duplicate/already processed/timeout/429/500/status processed/confirmed/finalized/error/`getMinimumBalanceForRentExemption` (1032/3344 bytes); retries tested via Host scheduling, confirmed resend only same bytes. |
| plugins `terminal` | Text and JSON project the same `WriteReport`/`Preview`; confirmation input rejects blank/wrong digest/non-TTY; sensitive data absent from stdout/stderr; output for every state and error code; new obligation/UserMetadata/rent explicit, obligation close warning. |
| host `cli` | Table-driven order, value passing, read-only commands do not initialize signer/tx-submit; write command full offline flow (fake signer socket, scripted RPC, virtual clock, temp config/signer dir) covering existing deposit on the two example obligations (no new obligation), no-obligation wallet new deposit (including UserMetadata, rent, atomic rollback), withdraw success and every fail-closed terminal; CLI does-not-read-keys boundary tests (cargo tree/binary symbol/source scan/fake request no key path/no secret output/control socket client absent from CLI); Signer Host independent process integration tests (run when openssl present, tests generate ephemeral key; missing openssl fails explicitly, not silently skipped). |
| Global | Each PR runs `cargo fmt --all -- --check`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`; existing read-only R1–R8 and contract/suite keep passing. |

**Mainnet and opt-in policy**:

- Default `cargo test` makes no network connections, signs no real transactions, reads no real keys or passphrases; CI has no real keys.
- Optional `#[ignore = "requires network; opt in ..."]` mainnet **simulation** smoke: user manually runs with `KAMINO_RUN_MAINNET_SMOKE=1`, only reads public wallet/obligation/reserve accounts and RPC to build unsigned transaction and `simulateTransaction` (no signing, no sending), not in CI, not a release gate; observation only, no price/latency parity threshold.
- **P0 does not allow real mainnet writes** (chairman decision): no real send flow or real key tests; mainnet only manual opt-in **simulation**. Any future real mainnet write needs separate approval/plan, not in CI, not run automatically by workers/agents; CLI provides no background/scheduled automatic send.
- Mainnet write risks (for future approval evaluation): secret key leak, weak/guessed passphrase, unlocked cache window memory attack, fake RPC responses, wrong market/obligation/reserve/mint/amount, LTV/health misjudgment, liquidation risk, withdrawal closing obligation, liquidity or cooldown, priority fees and MEV, stuck/unknown transaction, duplicate injection or withdrawal, rent loss, program upgrade or IDL drift, signer process controlled by same-UID malicious program. Human gates: no signer by default, must start Signer Host and unlock, full preview + secondary confirmation each transaction (new obligation explicit), fee/rent/quote caps, unknown state never auto re-signs. This P0 implements no threshold-lowering features (`--yes`, background signing, service auto-send).

## 9 Composability, local guarantees, and trade-offs

| Design proposal | Alternative and cost | Local guarantee/acceptance evidence |
|---|---|---|
| CLI Host and Signer Host are two independent binaries and Unix sockets; signing only in Signer Host | Same-process plugin easier but CLI memory holds key; CLI directly spawning openssl subprocess needs CLI to hold key path and passphrase, hard to prove no key read | Dependency tree/symbol check + protocol test + process boundary test + permission check → CLI does not read keys (§5.4) |
| Confirmation binds immutable intent and bounds; signature binds frozen transaction bytes | Binding whole unsigned transaction digest requires re-confirmation on every blockhash change; binding only intent without checking rebuilt transaction could be tampered | Component exhaustively tests intent/digest mutation; before execute re-verify plan within bounds; outside bounds returns `NeedsPreview`; signer signs only simulated bytes |
| Local canonical TransactionPlan sole builder; KTX only decode-verification adapter / currently unused | KTX-only is fast but lacks obligation param and cannot prove content/amount; local builder needs explicit layout/account tests | Transaction serialize vectors + plan golden + decode comparison + unknown program rejection; KTX lacks obligation param and no opaque signing |
| `deposit-collateral` auto-creates obligation only when complete scan of target market finds zero and preview explicit + secondary confirmation; `initUserMetadata`/`initObligation`/refresh/deposit atomic in same transaction | Create then deposit separately avoids oversized transactions but leaves orphan obligation or needs extra confirmation; silent creation or guessing id violates user authorization | Account scan 0/1/multiple/failure fixtures; complete creation plan account/order vectors; atomic rollback and rent/size tests; existing example path creates no new obligation; digest binds create decision |
| After signing only resend same signed bytes; unknown result no re-sign | Auto-rebuilding new transaction reduces failures but may double inject/withdraw | tx-submit and execution state machine failure matrix; `SignAgain` missing cell; scripted RPC proves single signature/duplicate/timeout/expired terminal states |
| P0 only KLend collateral deposit/withdraw, V2 canonical, farm/queue/non-P0 products fail closed; initObligation limited to zero-obligation market and preview confirmation | Doing all products at once is larger, with many LUT/DEX/farm accounts and unverified semantics; farm/queue need more official evidence | Each operation has independent plugin/fixture under same transaction component; P0 rejects unsupported states, P1 may extend separately; no Earn/Farms/Liquidity this round |
| Tests use runtime-generated test keys and scripted ports | Putting real keys or fixed secret-key test vectors into fixtures is convenient but violates secret policy and risks misuse | Test scan confirms repo has no secret keys/passphrases; openssl tests dynamically generate keys; default tests zero network; opt-in simulation only |

**Global guarantees** (pending implementation verification):

1. Intent/confirmation/signing/send boundary: any transaction content change not covered by confirmed bounds cannot reach signer; any resend creates no new signature; any unproven on-chain result is not marked confirmed.
2. Key isolation: CLI/Host binary and dependency closure contain no OpenSSL/key parser/control socket client; keys only in Signer Host (OpenSSL EVP and in-memory cache), unlock window limited by idle timeout/lock/zeroization; secrets never appear in config, logs, output, or repo.
3. Five-layer separation: protocol plugins output only canonical plan, components do confirmation and execution policy, Host only table-driven wiring; replacing signing provider (OpenSSL/hardware) or RPC source does not change confirmation/idempotency rules.
4. Read-only zero regression: write tasks never enter read-only command tables, binding store unchanged; existing query tests and output contracts preserved.

## 10 Finalized decisions and residual unverified risks

The chairman decided all options on 2026-12-18; this plan is finalized as follows and no longer lists pending items:

1. **Signer form**: independent local Signer Host + Unix socket (option A); CLI/Host do not link OpenSSL, do not read keys, do not connect control socket. Alternative in-process/CLI openssl subprocess/hardware provider kept only for threat-model comparison, not implemented.
2. **Passphrase policy**: Signer Host in-memory cached unlock (option B); unlock obtains passphrase from TTY/fd via `kamino-signer unlock` sent over control socket, unlocks once and caches unlocked Ed25519 key, idle timeout (default 300 seconds)/explicit lock/SIGTERM/key-file change zeroizes and returns `Locked`; failure count limit; passphrase never through CLI, never on disk, never in args/env/log. Unlock window memory exposure risk explicit in §5.3.
3. **`initObligation`**: supported in P0; when `deposit-collateral` complete scan proves zero wallet-owned obligations in target market and `--obligation` omitted, same transaction (`initUserMetadata` if needed → `initObligation` tag=0/id=0/seed default → `refreshReserve` → `refreshObligation` → `deposit V2`) automatically creates and deposits; preview must explicitly show obligation creation, PDA, tag/id, UserMetadata (if needed), rent items and source, with secondary confirmation; never silently create; failure atomically rolls back whole transaction. Example wallet's two existing obligations take existing path; `withdraw-collateral` never creates obligation; P0 does not allow custom tag/id/seed, multiple obligations select existing via `--obligation`.
4. **Withdraw amount semantics**: collateral cToken base units + `--all` (option A); preview also shows expected underlying liquidity floor and bounds; if CLI does not provide liquidity token amount mode, future conversion needs separate case.
5. **Mainnet real-write threshold**: P0 only allows manual opt-in mainnet simulation (no signing, no sending); **P0 does not allow real mainnet writes** (option A); future real writes need separate approval.
6. **Hardware wallet**: Signer protocol reserves provider field (`openssl|hardware`) and error codes (`SignerProviderUnsupported`/`HardwareSignerUnavailable`) from P0; design only, P0 implements only OpenSSL provider.
7. **V1 compatibility**: P0 builds only V2 combined instructions (official SDK default); V1 only understood/vector comparison, not signed.

**Residual unverified risks (to verify T1/T4 before implementation, not pending chairman decisions)**:

- Raw on-chain account bytes of the two example obligations/reserves not captured yet (only public Portfolio snapshot); fixtures need public RPC read-only capture or synthetic layout with notes.
- Actual simulation, account size, and 1,232-byte limit of `initUserMetadata` (`user_lookup_table=default`, no LUT) + `initObligation` + `refreshObligation` (empty remaining accounts) + `deposit V2` in one transaction; if cannot fit in one transaction fail closed, no splitting.
- V2 optional farm account placeholders and farms program serialization verified with vendor interface/IDL fixture.
- OpenSSL EVP API/version matrix (3.x, 4.1.1 CLI measured) and `mlock`/zeroize platform effectiveness; fail closed when unsupported.
- Actual rent lamports, SOL balance, and bounds pinned by scripted RPC fixtures.
- At runtime if someone creates the same PDA/UserMetadata after preview, simulation/execution fails; no auto-rebuild or id change, requires new preview/confirmation.

## 11 Source list

- `vendor/klend/programs/klend/src/lib.rs`, `handlers/handler_deposit_reserve_liquidity_and_obligation_collateral.rs`, `handlers/handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs`, `handlers/handler_init_obligation.rs`, `handlers/handler_init_user_metadata.rs`, `handlers/handler_refresh_obligation.rs`, `handlers/handler_refresh_obligation_farms_for_reserve.rs`, `lending_market/{lending_checks,lending_operations,withdrawal_cap_operations}.rs`, `state/{obligation,reserve,lending_market,types,referral}.rs`, `utils/{macros,refresh_ix_utils,accounts,consts}.rs`.
- `vendor/klend/libs/klend-interface/src/instructions/{deposit,withdraw,refresh,obligation,referrer}.rs`, `helpers/{deposit,withdraw,common,info,lifecycle}.rs`, `pda.rs`, `util.rs`, `errors.rs`.
- `Kamino-Finance/klend-sdk`: `src/idl/klend.json`, `src/classes/action.ts` (`buildDepositTxns`, `buildWithdrawTxns`, `getWithdrawCollateralAmount`, `getFarmAccountsForReserve`, `addSupportIxs`, `buildInitObligationSetupIxs`, `buildUserMetadataSetupIxs`), `src/utils/ObligationType.ts` (Vanilla tag=0/id=0, PDA seeds).
- KTX OpenAPI: `https://api.kamino.finance/ktx/documentation/json` (checked 2026-12-18 at `/tmp/kamino-research/ktx-openapi.json` about 47 KB; `/ktx/klend/deposit`, `/ktx/klend/withdraw` required fields only wallet/market/reserve/amount, no obligation).
- Docs: `https://docs.kamino.com/build/developers/borrow/operations/withdraw.md`, `deposit.md`, `https://docs.kamino.com/curators/markets/withdrawal-queue.md`, `https://docs.kamino.com/learn/borrow/managing-a-loan.md`.
- Local OpenSSL 4.1.1 measurements (§2.1, §5.2); test keys generated in `/tmp` then deleted, not written to repo or memory files.
