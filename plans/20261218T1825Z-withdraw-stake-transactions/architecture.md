# Kamino Agent Plugin｜KLend Obligation 抵押品注入與提取交易架構（草案）

**架構設計司提案 · 2026-12-18 · 20261218T1825Z-withdraw-stake-transactions**

本文件是未經批准的設計草案，stage 為 `draft`。本輪只交付架構，不實作交易功能、不改 main、不改版本號。

## 1　需求依據與現況

董事長透過董事長辦公廳主任澄清本次主要目的：

> 支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」——即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn vault withdraw、Farms stake 或 Liquidity。

> 「stake」按董事長澄清理解為抵押品注入，不是 Farms staking。

董事長新增方向：

> 1) 可以寫一個 OpenSSL 插件，讓私鑰通過 OpenSSL 加密儲存；2) 讓 CLI 可以不讀取金鑰就送交易。

現況基線：`~/kamino-agent-plugin` main `@ 671d222`（2026-12-18）。現有 CLI 只有唯讀命令 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network`、`--config`、`--rpc-url`、`--portfolio-url`、`--metrics-url`。既有五層工作區有 12 個 crate：kernel、data、components（task-contract、wallet-binding、positions-query、position-reconcile）、plugins（portfolio、klend、metrics、rpc、store、terminal）、host（cli）。既有正式計劃 `plans/20261217T1514Z-wallet-positions` 與 `plans/20261218T1359Z-live-rpc-portfolio` 明定唯讀；本計劃只新增 KLend collateral 寫入交易能力，不改既有唯讀計劃的批准內容或既有 R1–R8。

目前測試錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r` 有兩個 obligation：

| obligation | lending market |
|---|---|
| `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh` | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |
| `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw` | `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk` |

設計不硬編碼任何錢包、obligation 或 market；目標是任何已綁定錢包及其既有 wallet-owned obligation。上述地址只作 fixture／驗收範例（公開地址，非私鑰）。

**本機**沒有真實私鑰、passphrase、簽名器或交易簽名程式；所有金鑰與簽名設計都是待實作契約，測試只能用執行時產生的測試金鑰（絕不放入版本庫或 fixture）。

## 2　官方與原始碼證據

### 2.1 查證來源

- repo `vendor/klend` 快照（排除於工作區與建置；v1.28.1 參考介面，詳見 `vendor/README.md`）：
  - `programs/klend/src/lib.rs`、`handlers/handler_deposit_reserve_liquidity_and_obligation_collateral.rs`、`handlers/handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs`、`handlers/handler_init_obligation.rs`、`handlers/handler_refresh_obligation_farms_for_reserve.rs`
  - `lending_market/lending_checks.rs`、`lending_market/lending_operations.rs`、`lending_market/withdrawal_cap_operations.rs`
  - `state/obligation.rs`、`state/reserve.rs`、`state/lending_market.rs`、`state/types.rs`、`utils/macros.rs`、`utils/refresh_ix_utils.rs`
  - `libs/klend-interface/src/instructions/{deposit,withdraw,refresh,obligation}.rs`、`libs/klend-interface/src/helpers/{deposit,withdraw,common,info}.rs`、`libs/klend-interface/src/pda.rs`、`libs/klend-interface/src/util.rs`
- 官方 SDK 原始碼（2026-12-18 查閱 `Kamino-Finance/klend-sdk` 至本機 `/tmp/kamino-sdks`，不提交）：
  - `src/idl/klend.json`、`src/classes/action.ts`（`buildDepositTxns`、`buildWithdrawTxns`、`getWithdrawCollateralAmount`、`getFarmAccountsForReserve`）、`src/classes/actionTypes.ts`
- 官方文件：
  - `https://docs.kamino.com/build/developers/borrow/operations/withdraw.md`、`build/developers/borrow/operations/deposit.md`、`build/developers/borrow/operations/borrow.md`
  - `https://docs.kamino.com/curators/markets/withdrawal-queue.md`、`learn/borrow/managing-a-loan.md`
- Kamino Transactions API（KTX）OpenAPI：`https://api.kamino.finance/ktx/documentation/json`（2026-12-18 查閱）與文件頁 `build/api-reference/borrow/actions/{deposit,withdraw}/klend-{deposit,withdraw}.md`。
- 本機 OpenSSL 實測：`OpenSSL 4.1.1 1 Dec 2026`（darwin64-arm64-cc）；在 `/tmp` 臨時目錄動態產生測試用 Ed25519 金鑰，驗證 `genpkey -algorithm ED25519`、`pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -scrypt`、`pkey -pubout -outform DER`、`pkeyutl -sign -rawin`（64-byte 簽名）與 `pkeyutl -verify -rawin` 皆可用。實際產品不把任何測試金鑰或 passphrase 放入版本庫。

### 2.2 KLend 抵押品注入：實際指令、帳戶與 V1/V2 差異

區分兩組容易混淆的指令：

- `depositReserveLiquidity`（只鑄 cToken 到錢包，無 obligation）與 `depositObligationCollateral`（把既有 cToken 存入 obligation）是分開的兩步；本計劃**不使用**這兩步組合。
- 本計劃使用合併指令：
  - V1：`depositReserveLiquidityAndObligationCollateral(amount: liquidity_amount: u64)`
  - V2：`depositReserveLiquidityAndObligationCollateralV2(amount: liquidity_amount: u64)`

`vendor/klend` 核實結果：

| 項目 | V1 | V2（**P0 canonical**） |
|---|---|---|
| Handler | `process_v1`：先 `check_refresh_ixs!` 驗證 instruction sysvar 中緊接在前的是 `refresh_reserve`、`refresh_obligation`（若 reserve 有 farm 另有 farm refresh 前後指令），再呼叫 `process_impl` | `process_v2`：以 `&ctx.accounts.deposit_accounts` 呼叫 `process_impl`；之後 `refresh_farms!` 刷新 reserve collateral farm；**沒有** `check_refresh_ixs!`，也不依賴 instruction sysvar 位置檢查（仍保留該帳戶給共用帳戶結構） |
| 帳戶差異 | `DepositReserveLiquidityAndObligationCollateral` 帳戶；無 farms program，無 optional farm accounts | `deposit_accounts` 同 V1 帳戶；新增 `farms_accounts: OptionalObligationFarmsAccounts { obligation_farm_user_state: Option<AccountLoader<UserState>>, reserve_farm_state: Option<AccountInfo> }` 與 `farms_program: Program<Farms>`；optional 帳戶缺席時以 KLend program id 佔位（`optional_account` 的 Anchor 約定），`farms_program` 固定 `FARMS_PROGRAM_ID` |
| args | `liquidity_amount: u64` | `liquidity_amount: u64` |
| Farm 行為 | 若 reserve 有 collateral farm，前置 `refresh_obligation_farms_for_reserve` 由呼叫者提供 | 內建 `refresh_farms!`：若 reserve 的 `farm_collateral` 非 default，需要兩個 farm accounts，否則 `FarmAccountsMissing`；P0 偵測到任何 collateral farm 直接 fail closed（見 §2.5），不傳 farm accounts |

**V2 帳戶順序**（依 `libs/klend-interface/src/instructions/deposit.rs` 與 `handler_...` 結構核對；T1 以固定向量再次驗證）：

1. `owner`（signer, writable）
2. `obligation`（writable；`has_one = lending_market`、`has_one = owner`）
3. `lending_market`（readonly）
4. `lending_market_authority`（PDA `[b"lma", lending_market]`；readonly）
5. `reserve`（writable；`has_one = lending_market`）
6. `reserve_liquidity_mint`（readonly；`address = reserve.liquidity.mint_pubkey`）
7. `reserve_liquidity_supply`（writable；`address = reserve.liquidity.supply_vault`）
8. `reserve_collateral_mint`（writable；`address = reserve.collateral.mint_pubkey`）
9. `reserve_destination_deposit_collateral`（writable；`address = reserve.collateral.supply_vault`）
10. `user_source_liquidity`（writable；錢包 SPL token account，mint = reserve liquidity mint，authority = owner）
11. `placeholder_user_destination_collateral`（optional，缺席用 KLend program id 佔位；readonly）
12. `collateral_token_program`（`TOKEN_PROGRAM_ID`，readonly）
13. `liquidity_token_program`（reserve liquidity token program，可為 Token 或相容 Token-2022；readonly）
14. `instruction_sysvar_account`（SysvarInstructions，readonly）
15. `obligation_farm_user_state`（optional placeholder；P0 不使用）
16. `reserve_farm_state`（optional placeholder；P0 不使用）
17. `farms_program`（`FARMS_PROGRAM_ID`，readonly）

**Deposit handler 行為**（`handler_deposit_reserve_liquidity_and_obligation_collateral.rs` / `lending_operations.rs`）：

1. `deposit_reserve_liquidity_and_obligation_collateral_checks`：`user_source_liquidity != reserve liquidity supply`；reserve status 非 Obsolete、version 等於 `PROGRAM_VERSION`、非 emergency mode；Token-2022 只允許支援的 liquidity token extensions。
2. `refresh_reserve`（handler 內先 refresh 一次），計息並更新 reserve；`deposit_reserve_liquidity` 再檢查 reserve 不 stale、`liquidity_amount != 0`；以 `compute_depositable_amount_and_minted_collateral` 計算：
   - `minted_collateral = floor(liquidity_amount × collateral_supply / total_liquidity)`（`collateral_exchange_rate().liquidity_to_collateral`）。
   - `actual_liquidity_deposited = ceil(minted_collateral × total_liquidity / collateral_supply)`（`collateral_to_liquidity_ceil`），protocol 以 `require_gte(liquidity_amount, actual_liquidity)` 保證 **actual ≤ requested**。
   - 檢查 `new_reserve_liquidity_supply = existing total supply + actual_liquidity ≤ reserve.config.deposit_limit`，否則 `DepositLimitExceeded`。
   - `sub_from_withdrawal_accum(&mut reserve.config.deposit_withdrawal_cap, actual_liquidity)`：存款會扣減該儲備的淨提款 cap 累計（時間語意見 `withdrawal_cap_operations.rs`）。
3. `deposit_obligation_collateral`：obligation 必須在當前 slot 已 refresh（否則 `ObligationStale`）；檢查 reserve 的 `disable_usage_as_coll_outside_emode`／elevation group／max reserves as collateral 等；以 `find_or_add_collateral_to_deposits` 找或新增 deposit 項目（最多 8 個 deposits，5 個 borrows）；collateral 數量加到 obligation；`post_deposit_obligation_invariants` 檢查 `NetValueRemainingTooSmall`、若已有 deposited value 且新 LTV 比舊差 → `WorseLtvBlocked`，以及其他 elevation group／obsolete reserve 限制。
4. token transfer：把 `actual_liquidity` 從 `user_source_liquidity` 轉到 `reserve_liquidity_supply`，並把 `minted_collateral` cToken 直接鑄到 `reserve_destination_deposit_collateral`（reserve collateral supply vault；**不**需要用戶 cToken ATA）；`post_transfer_vault_balance_liquidity_reserve_checks` 核對 vault 餘額與 reserve 帳本一致。
5. `refresh_reserve` 第二次更新帳本，回傳 `DepositLiquidityResult { liquidity_amount: actual, collateral_amount: minted }`。

**P0 deposit 語義**：CLI 輸入 `requested_liquidity_amount: u64`，單位是 SPL token 的 base units（不是 decimal 文字、不是浮點）。Preview 必須同時顯示 requested、依 snapshot 計算的 actual deposited（≤ requested）與 exact minted collateral（cToken base units，附 cToken decimals），以及兩者換算；`requested - actual` 的 rounding dust 留在錢包，不轉出。Preflight 另檢查 reserve deposit limit、obligation deposit slots、reserve emergency/version、deposit disabled 等；若 snapshot 的 reserve 狀態在 simulate 時已變，模擬為準，超出 bounds／不一致即 fail closed。

### 2.3 KLend 抵押品提取：實際指令、帳戶與 V1/V2 差異

合併指令：

- V1：`withdrawObligationCollateralAndRedeemReserveCollateral(collateral_amount: u64)`
- V2：`withdrawObligationCollateralAndRedeemReserveCollateralV2(collateral_amount: u64)`（**P0 canonical**）

V1/V2 差異與 deposit 對稱：V1 用 `check_refresh_ixs!` 驗證指令 sysvar 內緊接前的 refresh reserve／obligation／farm；V2 包裝同一 `withdraw_accounts`，新增 `farms_accounts` 與 `farms_program`，主指令後 `refresh_farms!`，無 instruction-sysvar 位置檢查。V2 args 仍是 `collateral_amount: u64`。

**V2 帳戶順序**（依 `libs/klend-interface/src/instructions/withdraw.rs`）：

1. `owner`（signer, writable）
2. `obligation`（writable；`has_one = lending_market`、`has_one = owner`）
3. `lending_market`（readonly）
4. `lending_market_authority`（PDA；readonly）
5. `withdraw_reserve`（writable；`has_one = lending_market`）
6. `reserve_liquidity_mint`（readonly）
7. `reserve_source_collateral`（writable；`address = reserve.collateral.supply_vault`）
8. `reserve_collateral_mint`（writable；`address = reserve.collateral.mint_pubkey`）
9. `reserve_liquidity_supply`（writable；`address = reserve.liquidity.supply_vault`）
10. `user_destination_liquidity`（writable；錢包 SPL token account，mint = reserve liquidity mint，authority = owner）
11. `placeholder_user_destination_collateral`（optional placeholder）
12. `collateral_token_program`（`TOKEN_PROGRAM_ID`，readonly）
13. `liquidity_token_program`（readonly）
14. `instruction_sysvar_account`（readonly）
15. `obligation_farm_user_state`（optional placeholder）
16. `reserve_farm_state`（optional placeholder）
17. `farms_program`（`FARMS_PROGRAM_ID`，readonly）

**Withdraw handler 行為**（`handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs` / `lending_operations.rs` / `state/reserve.rs`）：

1. `withdraw_obligation_collateral_and_redeem_reserve_collateral_checks`：reserve 非 emergency、version 相符；`user_destination_liquidity != reserve liquidity supply`；Token-2022 擴充限制。
2. `withdraw_obligation_collateral`（`LtvMaxWithdrawalCheck::MaxLtv`）：
   - `collateral_amount == 0` → `InvalidAmount`。
   - reserve／obligation 必須在當前 slot 已 refresh（有 borrows 時價格檢查全部通過，否則 `ReserveStale`／`ObligationStale`）；找不到該 reserve 的 deposit → `ObligationCollateralEmpty`；obsolete reserve（`obligation.has_obsolete_reserves()` 且目標 reserve 為 Active）→ `ObligationInObsoleteReserve`。
   - **無 borrows**：`withdraw_amount = min(collateral_amount, deposited_amount)`；`collateral_amount == u64::MAX` 時取 deposited amount。
   - **有 borrows**：依 reserve max LTV／liquidation threshold 與 obligation 的 `max_withdraw_value` 檢查；`collateral_amount == u64::MAX` 時取最大可提取（floor 比例），明確金額則以 `div_ceil(withdraw_amount / deposited_amount)` 保守估算 value，超過最大值 → `WithdrawTooLarge`，為零 → `MaximumWithdrawValueZero`；`withdraw_amount == 0` → `WithdrawTooSmall`。
   - 更新 obligation、標記 stale、`post_withdraw_obligation_invariants`：新 collateral 市值小於 min accepted net value → `NetValueRemainingTooSmall`；若還有 deposited value 但總 deposited 市值 ≤ borrowed 市值或新 LTV ≥ 新 unhealthy LTV → `LiabilitiesBiggerThanAssets` 或 `WorseLtvThanUnhealthyLtv`。回傳實際扣除的 collateral 數量。
3. `redeem_reserve_collateral(reserve, withdraw_obligation_amount, clock, RedeemCollateralOptions::REGULAR)`：
   - `RedeemCollateralOptions::REGULAR = { add_amount_to_withdrawal_caps: true, use_withdraw_queue: false }`。
   - 以 `collateral_exchange_rate().collateral_to_liquidity(collateral_amount)` **floor** 得 `liquidity_amount = floor(collateral_amount × total_liquidity / collateral_supply)`。
   - `withdraw_freely_available(liquidity_amount)`：必須 ≤ `reserve.freely_available_liquidity_amount() = reserve.liquidity.total_available_amount - queued_liquidity_amount()`；否則 `InsufficientLiquidity`。`queued_liquidity_amount = collateral_to_liquidity(reserve.withdraw_queue.queued_collateral_amount)`。**不**使用 `use_withdraw_queue=true`，即不自動入隊或動用排隊抵押品。
   - `add_to_withdrawal_accum(&mut reserve.config.deposit_withdrawal_cap, liquidity_amount, timestamp)`：若 cap 的 interval 啟用且 `liquidity_amount > remaining_withdrawal_caps_amount` → `WithdrawalCapReached`。
   - burn reserve collateral 帳本、`withdraw_reserve.last_update.mark_stale()`。
4. token transfer：由 `reserve_source_collateral` 燒 cToken、由 `reserve_liquidity_supply` 轉 `liquidity_amount` 到 `user_destination_liquidity`；`post_transfer_vault_balance...` 核對。
5. **Obligation close**：handler 回傳 `obligation.is_active_deposits_empty() && obligation.is_active_borrows_empty()`；若為真呼叫 `close_account_loader` 關閉 obligation account（租金退回 owner）。P0 必須在 preview 明確警示 `ObligationWillClose`（若全部提取且無 borrows），並在報告記錄 obligation closed；若使用者不想關閉，只能提取較少 collateral；若 obligation 仍有 borrows，健康檢查會阻止清空並報錯。

**P0 withdraw 語義**：handler 的原語是 `collateral_amount: u64`（cToken base units）。本計劃**預設 CLI 輸入也是 collateral cToken base units**（或 `--all`）；preview 同時顯示 collateral base units／decimals 與依 snapshot 匯率計算的 expected liquidity（floor）及 bounds。不以 `u64::MAX` 作一般 CLI 輸入魔數；`--all` 由 Host 讀取 obligation 對應 reserve 的 `deposited_amount` 後當作明確 `collateral_amount` 傳入，若因 borrows 健康限制而提取全部會失敗，模擬即回報 `WithdrawTooLarge` 等而不簽名。是否另支援「以 liquidity token base units 指定提款」列為 §10 待董事長裁決（若採，需明確 conversion／rounding 方向，不能默認）。

### 2.4 Refresh 指令與帳戶需求

V2 handler 內部會 refresh reserve，但 obligation 的 `last_update` 仍須先在當前 slot 刷新（`ObligationStale`），且官方 SDK helper（`helpers/deposit.rs`、`helpers/withdraw.rs`）也明確要求提供所有 obligation 涉及的 reserves 並按以下次序建立指令：

1. **ComputeBudget**：官方 SDK 對 deposit／withdraw 預設 `extraComputeBudget = 1_000_000` CU；P0 plan 內含 compute budget 指令（具體上限由 T1 依 fixture／模擬鎖定，preview 顯示）。
2. **可選 ATA 建立**：withdraw 的 `user_destination_liquidity` ATA 若不存在，可在同一交易前置 idempotent create-ATA 指令（租金在 preview 顯示、bounds 包含）；deposit 的 `user_source_liquidity` 必須已存在且有足夠 token（不存在時 fail closed `SourceTokenAccountMissing`，不自動建立一個空帳戶假裝存入）。
3. **Refresh 每個 obligation 涉及的 reserve**：
   - 蒐集 obligation 的 active deposit reserves（按 obligation 內順序）與 borrow reserves（按順序）的聯集；目標 reserve 若尚未在該集合，也要包含。
   - 每個 `refresh_reserve` 帳戶（`libs/klend-interface/src/instructions/refresh.rs`）：`reserve`（writable）、`lending_market`（readonly）、optional oracle accounts（pyth、switchboard price、switchboard twap、scope prices；缺席用 KLend program id 佔位按 `optional_account` 約定，readonly）。需以實際 reserve 的 oracle config 提供。
   - SDK helper 次序：先 refresh 其他 obligation reserves，再 refresh 目標 reserve，再 refresh obligation。
4. **`refresh_obligation`**（`instructions/refresh.rs`、`helpers/common.rs`）：帳戶 `lending_market`（readonly）、`obligation`（writable），remaining accounts 依序：
   - active deposit reserves（obligation 的 deposit 順序，writable）
   - active borrow reserves（obligation 的 borrow 順序，writable）
   - 僅當 obligation 有 `referrer`（非 default）時，每個 borrow 一個 `referrer_token_state` PDA（`["referrer_acc", referrer, borrow_reserve]`，writable）；依 helper 規則 fee-taking reserve 的 token states 先按 borrow 順序，zero protocol take rate 的 padding 在後（T1 以 vendor helper 測試向量鎖定）。
5. **主 V2 指令**（§2.2／§2.3 帳戶順序）。
6. 以上全部在同一交易內；若交易超過 1,232 bytes，不自動拆成未確認交易；先嘗試 plan 指定的已驗證 LUT（v0 message）；仍超限即 fail closed `TransactionTooLarge`，不簽名。

### 2.5 Fail-closed 條件（P0）

以下全部在簽名前檢查或由模擬結果判定；任何一項成立即回固定錯誤、不簽名、不送出，也不自動執行替代操作：

| 條件 | 依據與判定 | 錯誤碼（建議） |
|---|---|---|
| obligation 不存在 | RPC 查 `--obligation` 帳戶不存在或 layout 不符／owner 非 KLend program | `ObligationNotFound` |
| obligation owner／market 不符 | `Obligation.owner != 確認錢包` 或 `Obligation.lending_market != --market` | `ObligationOwnerMismatch`／`ObligationMarketMismatch` |
| reserve 不屬於 market | `Reserve.lending_market != --market` 或 reserve account owner 非 KLend program | `ReserveMarketMismatch`／`ReserveNotFound` |
| 企圖建立新 obligation | 不支援 `initObligation`；無既有 obligation 即拒絕 | `ObligationInitUnsupported`（或 `ObligationNotFound`） |
| reserve 狀態／版本／emergency | `check_reserve_status_and_version`、`check_reserve_emergency_mode`：obsolete、`ReserveDeprecated`、`ReserveEmergencyMode`；withdraw 亦查 cToken usage blocked | `ReserveObsolete`／`ReserveVersionMismatch`／`ReserveEmergencyMode` |
| deposit disabled / 超限 | `DepositLimitExceeded`、`DepositDisabledOutsideElevationGroup`、`SameElevationGroupMismatch`、`MaxReservesAsCollateral`（8 個 deposits 滿） | 對應固定碼 |
| deposit 令 LTV 變差／價值過小 | `WorseLtvBlocked`、`NetValueRemainingTooSmall`、`ObligationStale`／`ReserveStale` | 對應固定碼 |
| withdraw 健康／LTV 不合格 | `WithdrawTooLarge`、`WithdrawTooSmall`、`MaximumWithdrawValueZero`、`NetValueRemainingTooSmall`、`LiabilitiesBiggerThanAssets`、`WorseLtvThanUnhealthyLtv`、`ObligationCollateralEmpty`、`ObligationInObsoleteReserve`、`InconsistentElevationGroup`；preflight 以刷新後 obligation／reserve 估算 projected LTV，simulate 結果為最終準則 | `WithdrawWouldViolateHealth`（映射上述錯誤） |
| reserve 可用流動性不足或 withdraw queue 限制 | withdraw 的 `liquidity_amount > reserve.freely_available_liquidity_amount()` → `InsufficientLiquidity`（`freely_available = total_available - queued_liquidity`；`queued_liquidity` 為 `withdraw_queue.queued_collateral_amount` 換算）；有排隊抵押品或 market queue flags 使自由流動性不足時，不能用 direct withdraw；**不自動 enqueue**。若 market queue 啟用而 direct path 模擬失敗，具體報 `WithdrawQueueRequired`／`InsufficientLiquidity`。 | `InsufficientLiquidity`／`WithdrawQueueRequired` |
| withdrawal cap 已滿 | `deposit_withdrawal_cap` interval 啟用且 `remaining_withdrawal_caps_amount < liquidity_amount` → `WithdrawalCapReached` | `WithdrawalCapReached` |
| collateral 目前 staked 在 farm，未能直接提取 | `reserve.farm_collateral != Pubkey::default()` 或 obligation 對應 `farms_user_state` 有 active stake／需要 V2 farm accounts；P0 不處理 farms，直接拒絕。不自行傳 farm accounts、不 `init_obligation_farms_for_reserve`、不 unstake／harvest。 | `CollateralStakedInFarm` |
| reserve／obligation stale、價格不可得、模擬 err／log error | simulate `err != null` 或 `ReserveStale`／`ObligationStale`／oracle 錯誤／`FarmAccountsMissing` | `SimulationFailed` 及固定原因 |
| 金額零、溢位、超出餘額／deposited、blockhash 過期、quote 超出 bounds | 本地算術檢查／simulate／blockhash expiry | `InvalidAmount`、`AmountOutOfBounds`、`InsufficientAmount`、`BlockhashExpired`、`BoundsExceeded` |
| ATA 不存在 | deposit source liquidity ATA 不存在（withdraw 可用 idempotent create-ATA；若建立成本超出 rent bound 則拒絕） | `SourceTokenAccountMissing`／`DestinationTokenAccountUnavailable` |

**Farm 特別說明**：V2 在 reserve 有 collateral farm 時需要 `obligation_farm_user_state` 與 `reserve_farm_state`，主指令後 `refresh_farms!` 會呼叫 `set_stake_delegated` 更新 farm 的 delegated stake（見 `handler_refresh_obligation_farms_for_reserve.rs`）。這超出 P0 範圍且會改變 farm 狀態；因此 P0 對任何 `farm_collateral` 非 default 或 obligation farm 有 active stake 的 reserve 直接 fail closed `CollateralStakedInFarm`，不建立 farm 帳戶、不更新 stake。

### 2.6 KTX 的邊界

KTX OpenAPI 的 `/ktx/klend/deposit` 與 `/ktx/klend/withdraw` 必填欄位只有 `wallet`、`market`、`reserve`、`amount`（decimal 文字），**沒有 obligation 參數**；`/ktx/klend/deposit` 文件說 deposit into a klend reserve、withdraw 說 withdraw from a klend reserve。因此：

- P0 **不使用 KTX 建構交易**；不簽任何 KTX opaque base64。官方 SDK 的 local helper（`helpers::deposit::deposit_to_obligation`、`helpers::withdraw::withdraw`）與 vendor `klend-interface` 是 canonical local builder 的參考實作。
- 若未來 KTX 增加 obligation 參數，KTX 只能作**解碼驗證 adapter**：Host 先以 `solana-tx` 把回傳交易解碼成 `TransactionPlan`，逐項驗證 program id、instruction discriminator、args、帳戶、fee payer、簽名者、金額與金額單位，並與本地 canonical plan 完全一致；不一致或含未知程式／額外指令即拒絕，絕不直接簽名。
- KTX `amount` 文件寫「Amount of liquidity token」（十進位 decimal 字串，非 lamports）；與本地 base-unit 整數不同；P0 不接受 decimal 文字作為簽名金額來源。

## 3　四元

| 四元 | 本案內容 | 狀態由誰持有／推進 |
|---|---|---|
| 物件 | 唯讀 binding、`WriteIntent`（操作、wallet、network、market、obligation、reserve、金額與單位、bounds）、目標快照（obligation／reserve／token accounts／slot）、`CollateralQuote`（deposit：requested／actual liquidity／minted collateral；withdraw：collateral／estimated liquidity／projected LTV）、`TransactionPlan`、`UnsignedMessage`、`SignedTransaction`、`SimulationOutcome`、`WriteReport`、signer 公鑰與 socket 設定、金鑰庫（只在 Signer Host） | 純資料，不自行改變；只有 host 注入的任務結果與確認事件產生新值 |
| 操作 | 驗證意圖、KLend 帳戶解碼、owner／market／reserve 關聯檢查、精確定點換算與 rounding（floor／ceil 與 bounds）、建立 refresh／main V2 canonical plan、交易編譯／解析／大小檢查、digest 計算、簽名驗簽、模擬結果分類、確認狀態歸約、signer 協議編解碼、OpenSSL 金鑰格式解析／解密／簽名錯誤分類 | 私有純函數，只讀輸入產生答案；無 I/O、無隱藏時鐘、無金鑰副作用 |
| 任務 | 交易授權／確認任務、交易執行任務、Solana 交易編譯任務、KLend collateral 計劃任務（deposit／withdraw）、signer client 任務、openssl signer 任務（只在 Signer Host）、tx-submit RPC 任務、終端預覽／確認／輸出任務 | 每個任務只持本次進度，消費操作答案與注入埠結果；逾時、重試、輪詢、退避不進任務狀態表 |
| 行動者 | **CLI Host**（`kamino-agent`）：讀唯讀 binding、建立未簽交易、連 signer socket、送交易；**Signer Host**（獨立 `kamino-signer`）：持有金鑰路徑與 OpenSSL、回應簽名；兩者各自為一個 actor | CLI Host 以表驅動 Host 任務狀態機推進本次命令；Signer Host 只處理 signer 協議請求，不執行 CLI 命令、不送交易、不改 binding；計時、重試、提示時間由各自 Host 在狀態表外排程 |

「CLI 不讀取金鑰」的架構含義：**CLI Host 行程的依賴圖、型別、設定與執行檔都不含 OpenSSL、金鑰檔案路徑或 passphrase 處理**；它只持有 signer socket 位址與 signer 公鑰，將未簽訊息 bytes 交給獨立 Signer Host，收取簽名後在本地驗證再送出交易。簽名者金鑰只在 Signer Host（及其 OpenSSL 子程序）記憶體中短暫存在（詳見 §5）。

## 4　五層歸屬

保持既有五層與依賴方向；新增與修改位置如下（T1 先建立可編譯骨架與共用宣告，後續 PR 各自填入實作）：

| 層 | 既有／新增位置 | 持有與讀取的宣告 | 不可出現 |
|---|---|---|---|
| kernel | 不改 | 既有 `machine!`、`data!` | 任何 KLend 名稱、交易指令、金鑰、網路細節 |
| data | `crates/data/shared` 新增純資料：`WriteOperation::{DepositCollateral, WithdrawCollateral}`、`WriteIntent`、`AmountSpec::{LiquidityBaseUnits(u64), CollateralBaseUnits(u64), AllCollateral}`、`WriteTarget::{KlendObligation { market, obligation }, KlendReserve { reserve, liquidity_mint }}`、`ObligationSnapshot`、`ReserveSnapshot`、`CollateralQuote`、`FeeBound`、`SignerPublicKey`、`SignerSocketPath`、`SignerIdentity`、`TransactionPlan`、`InstructionPlan`、`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignedTransaction`、`SimulationOutcome`、`WriteReport`、`WriteStatus`、`WriteErrorCode`、`ConfirmationDigest`、`Preview`；`task-contract` 新增 `TaskKind` 與 `WriteAuthority` 值 | 行為、I/O、OpenSSL 型別、金鑰 bytes、SDK 型別、socket 呼叫、HTTP、檔案路徑、KLend layout offset |
| components | 新 `crates/components/write-transaction`：意圖驗證、preview／確認綁定、執行政策（單次簽名、同 bytes 重送、未知不重簽、bounds 檢查、終態歸約）的任務狀態機；讀 data／task-contract 及 Host 傳入的抽象任務回答 | 只讀共用資料與任務宣告；以注入的任務 handle 推進；不命名插件或 host；不持有金鑰或網路客戶端 | OpenSSL、金鑰格式、檔案系統、HTTP、RPC method、KLend program id、layout offset、帳戶推導、金額換算細節、重試與計時 |
| plugins | 既有 `klend`：擴充 collateral 交易計劃任務（解碼 obligation／reserve、驗證 owner／market／關聯、定點換算 quote、建立 canonical refresh＋V2 plan、fail-closed 前置檢查；重用既有 layout／讀取）；`rpc`（保留唯讀）；`store`（不改）；`terminal`（新增 preview／確認輸入／`WriteReport` 文字與 JSON 投影）。新增：`solana-tx`（v0 message 編譯／ALT 解析／交易大小／解析／digest）；`tx-submit`（Solana JSON-RPC blockhash／simulate／sendTransaction／signatureStatuses）；`signer-client`（Unix socket 協議 client，只送 message bytes／取簽名，不含 OpenSSL）；`openssl-signer`（OpenSSL 金鑰庫讀取／解密／Ed25519 簽名；只被 Signer Host 連結） | 各自只讀 data／task-contract；插件互不依賴、不依賴 host 或元件實作；不判定整體確認政策；不持有共享設定寫入授權；不簽 KTX opaque blob | Host／其他插件實作、元件實作、確認政策分支、金鑰明文、重試／等待狀態、把私鑰或 passphrase 放入型別 |
| host | `crates/host/cli`：新增 `deposit-collateral`／`withdraw-collateral` 命令路由、兩階段 preview／confirm、Signer client 連線、tx-submit 與 klend 計劃插件按值組裝、Host 表外逾時重試退避；唯讀命令路由保持不變。新 `crates/host/signer`（套件 `kamino-agent-host-signer`、binary `kamino-signer`）：獨立 Signer Host，擁有 signer 設定（socket、金鑰路徑由 signer 自己持有）、接受 socket 請求、以 `openssl-signer` 任務解密／簽名、零化、審計；不依賴 `host/cli`，不送交易 | 只以任務宣告按值注入；CLI Host 相依樹不得包含 `openssl-signer`、`openssl` crate 或任何金鑰解析器；Signer Host 不解析交易意圖、只簽 Ed25519 訊息 bytes；計時與等待在狀態表外 | 業務規則在 host 重算、直接呼叫插件純函數、state machine 內的 sleep／retry 狀態、binding store 內的任何金鑰或寫入交易設定、命令列／環境變數／日誌中的 passphrase 或私鑰 |

### 4.1 共用宣告（T1 contract 輸出）

- `TaskKind` 新增（T1 定案命名）：`ValidateWriteIntent`、`ConfirmWriteIntent`、`ReadObligationTarget`、`PlanKlendDepositCollateral`、`PlanKlendWithdrawCollateral`、`CompileTransaction`、`SimulateTransaction`、`SignMessage`、`SubmitTransaction`、`CheckSignatureStatus`、`ProjectWriteOutput`。
- `WriteAuthority` 新增 `SignExactDigest`（只允許 `openssl-signer` 任務）、`ExternalTransactionBroadcast`（只允許 `tx-submit` 送出任務）。Host 仍獨佔 `HostExclusiveSharedWrite` 的本地 binding 寫入；交易送出非本地設定寫入，不進 binding store。
- `WriteReport` 是唯一輸出依據；包含 schemaVersion（T1 定案：沿用 `cli-output/v1` 的 command variant 或獨立 `tx-output/v1`，不改既有唯讀 schema）、command、operation、wallet、network、market／obligation／reserve、mint／decimals、amount（base units 整數＋exact decimal＋unit）、quote（collateral／liquidity／bounds）、previewDigest、signerPublicKey、status、signature（若已簽）、slot／confirmedAt／expiresAt、fee／rent、warnings、issues、nextAction。任何欄位不得含私鑰、passphrase 或金鑰內容。
- 所有新 crate 沿用 workspace version；不改版本號。

### 4.2 交易計劃與 KTX 邊界

每個 KLend 計劃任務交出 **canonical `TransactionPlan`**：有序 `InstructionPlan`（program id、account metas、data bytes、signer 旗標、writable 旗標）、必要 compute unit limit、需要解析的 LUT 位址、金額與 quote bounds、帳戶建立前置、費用／租金估計。交易 plan 是可驗證的資料，不是 base64 blob。

- **本地 builder 優先且 P0 唯一**：依 §2.2–§2.4 建立 `ComputeBudget`、（可選 ATA 建立）、refresh reserves、refresh obligation、主 V2 指令；所有程式 id、discriminators、帳戶順序、PDA、args 由固定向量／vendor interface 核對。
- **KTX 只可作解碼驗證 adapter**：KTX klend deposit／withdraw 目前無 obligation 參數，P0 不用；如未來接 KTX，必須先解碼成 plan 並與本地 canonical plan 對照，包含 obligation 與所有帳戶；不一致或未知 instruction 即拒絕，絕不簽名。
- **交易大小／LUT**：v0 message + ALT 後必須 ≤ 1,232 bytes；超限回 `TransactionTooLarge`、不自動拆成多個未確認交易；若需要前置交易，preview 明確列出且同樣經確認，但 P0 主操作僅一筆交易（無必須的前置交易，ATA 建立可包含於同一交易；若單筆超限，拒絕，不拆）。
- **Compute／fee**：官方 SDK 對 deposit／withdraw 預設加 1,000,000 CU 的 compute budget 指令；T1 鎖定指令位置／上限；fee/rent bounds 由確認的 `FeeBound` 約束；超出上限要求重新確認，估算失敗不默認為 0。

### 4.3 既有唯讀路徑的影響

- `bind`／`view`／`unbind`／`query` 的命令表、插件、JSON／文字輸出與 `store` 完全不變；write task 只出現在 write 命令路由，唯讀命令啟動不得連 signer、讀 signer 設定、建立 tx-submit 或載入金鑰插件。
- binding store schema 不新增 signer 或金鑰欄位；`Binding` 仍只是查詢目標，不授予簽名權。寫入 wallet 由 `--wallet` 或當前唯讀 binding 提供，signer 公鑰必須等於確認錢包；不自動改變 binding。
- 新增 data 形狀是 additive；既有 `Observation`／`Report`／JSON schema 不改；舊查詢仍為 `cli-output/v1`。
- 版本號不變。

## 5　簽名與金鑰安全邊界（保留董事長 OpenSSL 方向）

### 5.1 威脅模型與資產

要保護：(a) 私鑰 seed／已解鎖金鑰；(b) passphrase；(c) 授權簽名（避免未經確認的交易被簽）；(d) 交易發送權（避免錯誤／重複送出）。威脅包括同使用者惡意程式讀取可讀檔案／記憶體／process list；CLI 被注入未知交易或替換；RPC／KTX 惡意回應；shell history／環境變數／日誌／錯誤訊息／JSON 洩漏；swap／core dump／備份／版本庫誤存；signer socket 被其他本機使用者冒用；重放簽名請求。同一 UID 的使用者程序只要能讀金鑰檔（即使加密）仍可離線嘗試破解 passphrase；「CLI 不讀金鑰」是程式與行程邊界證明，不是對抗已取得同 UID 權限的惡意程式之絕對隔離；更強隔離可用獨立 OS 使用者、硬體錢包或簽名專用主機（列為選項）。

### 5.2 金鑰庫格式與 OpenSSL 用法（提案）

金鑰庫只由 Signer Host／`openssl-signer` 讀寫；CLI／Host 不接觸檔名或內容。

| 項目 | 設計 |
|---|---|
| 金鑰類型 | 只支援 Solana 所需的 **Ed25519**。公開地址 = 32-byte Ed25519 public key 的 Base58，與現有 `WalletAddress` 相容。不接受 RSA／EC／X25519／未加密私鑰作為寫入簽名金鑰。 |
| 檔案格式 | **PKCS#8 v1 加密 PEM Ed25519**：檔頭 `-----BEGIN ENCRYPTED PRIVATE KEY-----`。OpenSSL 產生與加密：`openssl genpkey -algorithm ED25519`，再 `openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256`（可選 `-scrypt` 或 PBKDF2 iterations；T1 鎖定最低參數與版本矩陣）。拒絕未加密的 `BEGIN PRIVATE KEY`、非 Ed25519 OID、多個 PEM block、截斷或非 PEM 二進位檔。 |
| 加密參數 | 提案預設：PBES2 + PBKDF2-HMAC-SHA256 + AES-256-CBC，iteration 數至少 600,000（依目標平台效能 T1 定案）；或 scrypt（OpenSSL `-scrypt`）。不使用無完整性保護的 legacy PEM、DES、RC4、MD5。解密失敗只回固定 `WrongPassphrase` 或 `KeyUnreadable`，不重試自動爆破（Signer Host 限制嘗試次數與延遲）。 |
| 公鑰／地址推導 | `openssl pkey -in key.enc.pem -passin fd:<fd> -pubout -outform DER`，解析 SPKI（Ed25519 OID 1.3.101.112，32-byte raw public key）；驗證與目標錢包相符。 |
| 簽名 | `openssl pkeyutl -sign -rawin -inkey key.enc.pem -passin fd:<fd> -in <message-fd/file> -out <sig-fd/file>`：Ed25519 直接簽完整 message bytes（不 prehash），輸出 64 bytes raw signature；或等價 OpenSSL EVP API。Host／signer 以 Ed25519 verify 簽名對應費付人公鑰。訊息檔與簽名檔非秘密，但仍用私密暫存目錄（0700，立即 unlink）或記憶體 fd／pipe；passphrase 只以 stdin／繼承 fd 傳子程序，不出現在 argv、環境變數、shell、日誌或檔案。 |
| Passphrase 提供 | 由 Signer Host 直接從使用者 TTY（不 echo，直接 `/dev/tty` 或同等安全提示）或繼承的 passphrase fd／askpass 取得，絕不經 CLI Host。政策（每次輸入 vs 解鎖快取）待董事長決定（§10）。解密後／快取金鑰或 passphrase 以 zeroizing buffer 保存，drop／鎖定／逾時時覆寫；`mlock` 盡力避免 swap、`setrlimit(RLIMIT_CORE, 0)` 防 core dump；金鑰檔備份／swap 不在本工具處理範圍，文件警示。 |
| 檔案與目錄權限 | 金鑰檔必須 regular file（非 symlink）、owner 為實際執行 Signer Host 的使用者、mode 0600（拒絕 group/other 位元；父目錄建議 0700）；建議 hard link 數 1；不跟隨 symlink；建立金鑰時以 0600 原子建立、拒絕覆蓋；不放在版本庫工作樹（若路徑在 repo 內預設拒絕，除非明確 override）。 |
| OpenSSL 依賴與版本 | 提案：Signer Host 內以**固定絕對路徑的 OpenSSL CLI 子程序**（`env_clear`、無 shell、短暫存在）做金鑰解密與簽名，使 CLI 行程不連結 OpenSSL；啟動時做 `openssl version` 與 capability probe，不支援 fail closed。T1 定義支援矩陣（至少 OpenSSL 3.x 與本機 4.1.1 已實測）。若改用 Rust OpenSSL binding，需明確處理 linked 版本、`OPENSSL_cleanse`／`EVP_PKEY_free`，且依賴只限 `openssl-signer` 插件，不進 CLI 相依樹。 |
| Failure handling | openssl 不存在／版本不符／子程序建立失敗／解密失敗／passphrase 錯／演算法不支援／簽名長度非 64／驗簽失敗／子程序逾時／signal 終止／PEM 損壞／權限錯誤／socket 權限或 peer 不符→固定錯誤碼、零簽名、關閉 fd、終止子程序、必要時清除金鑰快取；不 panic、不回顯未過濾 OpenSSL stderr、不退回明文或環境金鑰。 |
| 金鑰生命週期 | 金鑰由 Signer Host 初始化工具或使用者用 OpenSSL 產生／匯入；私鑰永不以明文落盤。匯入既有 Solana keypair JSON（若支援）須在記憶體 pipe 轉成 PKCS#8 加密 PEM，原明文不複製、不暫存；輪替時新檔寫入後原子替換並保留舊公鑰審計；本工具不自動上鏈轉移資產。 |

**本機實測證據**：OpenSSL 4.1.1 上，`genpkey -algorithm ED25519` 產生 48-byte PKCS#8 DER（含 32-byte seed）；`-scrypt` 模式產生 `ENCRYPTED PRIVATE KEY`；`pkey -pubout -outform DER` 得 44-byte SPKI（`302a300506032b6570032100` + 32-byte pubkey）；`pkeyutl -sign -rawin` 得 64-byte 簽名且 `-verify -rawin` 顯示 `Signature Verified Successfully`。其他 OpenSSL 版本矩陣須由 T1 探測確認。

### 5.3 Signer 邊界的替代方案評估

| 選項 | 行程與金鑰位置 | 威脅模型 | 權限與可驗收方式 | 成本／取捨 |
|---|---|---|---|---|
| **A. 獨立本地 Signer Host + Unix domain socket（建議基線）** | CLI Host 與 `kamino-signer` 兩個獨立行程；金鑰檔、passphrase、OpenSSL 只在 Signer Host（及短暫 OpenSSL 子程序）；CLI 只持有 socket 路徑與 signer 公鑰 | 隔離 CLI 被注入惡意交易、CLI 被替換、日誌／崩潰洩漏金鑰；簽名請求仍需使用者確認意圖；同 UID 惡意程式若取得 socket 可發待簽訊息（signer 需 peer UID／socket 0600 與可選每請求確認）；不防同 UID 直接讀加密金鑰檔離線破解 | CLI／Host binary 不相依 `openssl-signer` 或 OpenSSL；socket 目錄 0700、socket 0600、peer UID 檢查；協議只收 message bytes；fake socket + 系統呼叫審計證明 CLI 未開啟金鑰檔；signer 獨立測試動態產生金鑰 | 需管理 signer 啟動／socket 權限；使用者體驗需先啟動 signer；最清楚、可測試的邊界；可用獨立 OS 使用者或硬體簽名器加強 |
| B. in-process signer 插件（CLI 同行程連結） | CLI 行程內載入 `openssl-signer`；私鑰在 CLI 行程記憶體 | 同行程任何記憶體讀取／core dump／惡意插件可接觸金鑰；金鑰路徑與 passphrase 可能在同一行程；難以證明 CLI 未接觸金鑰 | 只能靠 crate 邊界、型別私有、依賴掃描證明「host 原始碼不呼叫」；OS 層無法區分 | 實作與 UX 最簡單；不符合「CLI 不讀金鑰」強證明要求；不建議作預設 |
| C. 每次由 CLI／host 啟動 `openssl` 子程序 | 私鑰由暫時的 openssl 子程序解密；CLI 行程持有金鑰路徑，若是 CLI 取得 passphrase 則 CLI 記憶體也有 passphrase | 子程序短暫；但 CLI 必須知道金鑰路徑、可能處理 passphrase、子程序繼承 fd／環境／暫存檔與 ptrace 風險；行程列表可見路徑；CLI 被注入可直接再啟 openssl 簽任意訊息 | 需證明 CLI 從不讀金鑰檔、passphrase 由獨立來源注入子程序；需 strace 檢查子程序與 fd；權限與環境清理困難；可作 Signer Host 內部實作細節，不等於 CLI 直接呼叫 | 不需常駐 daemon；但 CLI 接觸金鑰路徑／passphrase 風險高，驗收較難 |
| D. 外部硬體錢包／外部簽名服務（未來 provider） | 金鑰在硬體或遠端服務；本機只收簽名 | 實體／服務信任、供應鏈、釣魚確認；隔離最強之一 | 同一 signer protocol 的 provider 介面；使用者 presence 確認；模擬器／硬體測試向量 | P0 不實作；協議保留 provider 欄位與錯誤碼即可；需董事長決定是否納入日後版本 |

### 5.4 建議的 Signer 協議與「CLI 不讀金鑰」可證明性

本架構基線採 **選項 A**（待董事長確認；選 B/C 會改變邊界）：

- **CLI Host → Signer Host** 經 Unix domain socket（使用者私密 runtime 目錄，socket 0600、父目錄 0700；不支援 TCP，不聽網路）。協議版本化（JSON 長度前綴或等價 canonical 編碼），只含：
  - `GetIdentity`：無參數；回 `protocol_version`、`scheme=ed25519`、`signer_public_key`（Base58／32 bytes）、`network_supported=[mainnet-beta]`、可選 `provider=openssl|hardware` 預留欄位。
  - `SignMessage`：`request_id`、`message_bytes`（完整未簽訊息序列化 bytes，base64；有長度上限，絕不是交易 blob 或任意 file path）、`message_sha256`、`network=mainnet-beta`、`context`（operation 類別／確認 digest 的可公開摘要）。Signer 不解析 Solana 交易，只驗證訊息長度、網路、digest 一致；回傳 `signature` 或固定 `error_code`。
  - 不提供「簽任意檔案／任意 hash／任意文字」或匯出私鑰的請求；不允許路徑、URL、命令、環境變數參數。
- **權限與授權**：socket 由 Signer Host 建立且拒絕已存在且非自己的 socket；accept 時檢查 peer UID 等於 signer 使用者（Unix `LOCAL_PEERCRED`／`getpeereid` 或等價平台實作；T1 鎖定 macOS／Linux 方法）；限制 frame 大小與逾時；同一時間只允許有限請求；可選要求 signer 端也顯示待簽 digest 並由使用者確認。請求只待簽訊息，不含金鑰、passphrase 或錢包路徑。
- **CLI Host 的驗收邊界**：
  1. **編譯期相依樹／符號檢查**：`cargo tree -p kamino-agent-host` 與其二進位不得包含 `openssl-signer`、`openssl`、任何金鑰解析／PEM 函式庫；`kamino-agent` binary 內不得出現 `PRIVATE KEY`、`pkeyutl`、`genpkey`、`passphrase` 處理符號（測試／CI 掃描驗證）。
  2. **型別與原始碼掃描**：Host／`signer-client`／`terminal` 型別不存在私鑰、passphrase、keystore path 欄位；原始碼禁止字串／API；`compile_fail` 證明金鑰型別不可從 CLI crate 匯入。
  3. **協議測試**：fake signer server 斷言 CLI 送出請求只有 message bytes、digest、network、request ID，沒有檔案路徑、私鑰或 passphrase；CLI 收到簽名後在本地驗證 Ed25519 簽名才組裝交易送出。
  4. **行動者測試**：整合測試啟動獨立 `kamino-signer` 程序（動態產生測試金鑰與 passphrase），確認只有 signer 行程開啟金鑰檔、CLI 行程只連 socket；在支援的 CI 平台以 `strace`／`fs_usage` 等系統呼叫追蹤（可選 opt-in e2e）驗證 CLI 行程 `open/openat` 清單不含金鑰檔；無系統呼叫工具時至少以 OS 權限隔離（signer 以另一 OS 使用者執行，CLI 無金鑰目錄讀取權）作驗收選項。
  5. **秘密衛生測試**：在 CLI 參數、環境變數、設定、日誌、stdout/stderr（含 JSON／錯誤）、binding 檔、測試輸出中掃描測試 passphrase 與私鑰 seed 不得出現；測試金鑰只在執行時於私有暫存目錄產生，結束刪除。
- **CLI 送出交易**：CLI 取回簽名後，以 `solana-tx` 組裝 signed transaction、驗證簽名對應確認錢包、再交 `tx-submit` 的 `sendTransaction`；簽名 bytes 是公開資料，可出現在報告 signature 欄位，但金鑰永不離開 Signer Host。
- **Signer Host 不依賴 CLI Host**：`crates/host/signer` 只依賴 data、task-contract、kernel、`plugins/openssl-signer`；不依賴 `host/cli`、terminal、`plugins/klend`；`kamino-signer` 不執行 `query`、不連 Portfolio／KTX／KLend、不改 binding。

## 6　交易流程與狀態機

### 6.1 端到端次序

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
  U->>C: 明確二次確認（綁定 digest）
  C->>C: Build versioned message (fresh blockhash, compute, optional ATA)
  C->>R: simulateTransaction (unsigned, sigVerify=false)
  R-->>C: simulation outcome (err/logs/units) + fee/rent
  alt 模擬失敗、健康/流動性/queue/cap/farm 不合格或超出 bounds
    C-->>U: 拒絕（未簽名、未送出）
  else 可簽
    C->>S: GetIdentity / SignMessage(exact unsigned message bytes)
    U->>S: passphrase / signer 端確認（依政策）
    S-->>C: signature + signer public key
    C->>C: verify signature == confirmed wallet, assemble frozen signed tx
    C->>R: sendTransaction(signed bytes, signature)
    R-->>C: signature / already processed / error
    C->>R: getSignatureStatuses until terminal or timeout
    C-->>U: WriteReport (confirmed/failed/unknown + signature)
  end
```

次序要點：

1. **先讀鏈上狀態再報價**：KLend plugin 以當前 obligation／reserve／token accounts（記錄 slot）建立 plan 與 quote；不用舊 Portfolio 快照建立可簽名交易。若讀取失敗、缺帳戶或 slot 不一致，回報缺口，不簽名。
2. **先預覽再確認，再建構／模擬，再簽名**：預覽顯示目標、精確 base-unit 金額、deposit requested／actual／minted collateral 或 withdraw collateral／expected liquidity、bounds、租金／費用上限、ATA 建立、obligation 關閉警告、健康風險。確認綁定**不可變意圖、目標、金額、收款人、費用上限、租金上限、quote bounds、政策版本**；build／simulate 可取得新 blockhash 與等價帳戶，但重新驗證交易仍在已確認 bounds 內。任何實質欄位改變（目標、market、obligation、reserve、mint、金額、收款人、signer、額外指令、費用／租金超越上限、quote 超出 bounds、obligation 將被關閉）即使確認失效，必須重新預覽／確認。
3. **模擬在簽名前**：`simulateTransaction` 對未簽訊息執行（`sigVerify:false`、`replaceRecentBlockhash:false`，commitment 明確），保存 err／logs／units／帳戶。任何 fail-closed 條件（§2.5）或模擬 err → 不簽名、不送出。模擬成功後才呼叫 signer。
4. **簽名一次**：signed transaction bytes 凍結；簽名後不再改動任何 bytes。Host 以簽名公鑰與確認錢包比對，失敗不送出。為避免等候 passphrase／signer 端確認期間 blockhash 過期，Signer Host 應在短時限內回應；若在簽名前過期，因尚未產生簽名也未廣播，Host 可在同一確認 intent bounds 內重取 blockhash、重建並重新模擬；若簽名後、任何送出前 blockhash 已過期，不得送出也不重簽，回報 `ExpiredBeforeBroadcast`，新嘗試須重新確認。
5. **送出後只重送同一 signed bytes**：見 §6.3。
6. **時間與等待在 Host 外**：RPC 逾時、重試、退避、確認輪詢是 Host 在狀態表外的排程，不進 component state machine；狀態機只接受離散事件，可在虛擬時鐘下窮舉。

### 6.2 確認綁定與不可變目標

- `WriteIntent` 凍結：`command`、`operation`（DepositCollateral／WithdrawCollateral）、`network`（只 mainnet-beta）、`wallet`（目標 wallet，等於 signer 公鑰）、`market`、`obligation`、`reserve`、`liquidity_mint`、`amount`、`fee_bound`／`rent_bound`／`quote_bounds`、`policy_version`、`confirmation_nonce`。目標帳戶綁定後不可由後續 RPC 回應替換；plugin 只能驗證或回報不符。
- `Preview` 欄位（文字與 JSON 同源）：wallet／network、operation、market／obligation／reserve、owner 驗證結果、mint／symbol／decimals、input amount（base units＋exact decimal＋unit）、deposit requested／actual liquidity（≤ requested）／minted collateral（exact）／rounding dust；withdraw collateral／expected liquidity（floor）／bounds、current／projected LTV／health（若可算）、rent（ATA 若建立）、estimated fee／compute units／compute limit、refresh／ATA／main 指令摘要、warnings（不可逆、obligation 將關閉並退租金、借貸健康、reserve queue/cap／farm 風險、unknown quote）、policy、confirmation digest。
- `ConfirmationDigest = SHA-256(version || canonical(intent fields) || canonical(bounds) || signer_pubkey || policy_version)`（固定欄位順序、明確長度前綴，T1 定案）；確認輸入必須匹配 digest（TTY 模式要求輸入表示同意的片語或完整 digest；非 TTY／JSON 模式需第二階段 `--confirm-digest <hex>`；不得有 `--yes` 預設通過）。digest 只公開摘要，不涉密鑰。
- Host 不保存確認狀態到跨行程檔案；每次執行重新建立並驗證 digest；兩階段分開執行時第二階段重建相同意圖／bounds 並比對 digest，任何差異要求重新預覽。
- **未知／不可確認結果**：已簽名或送出但無法鏈上確認時，報告 `Unknown`／`Unconfirmed`，顯示 signature（若有）與查詢方式；不得自動新 blockhash 重簽；新嘗試須新 intent／新確認（新 attempt），報告標示先前 signature。

### 6.3 簽名後冪等、重送與失敗表

Solana 交易以 signature 為身分；同一份 signed bytes 重送不新增第二筆有效交易；以新 blockhash 重建再簽會產生不同 signature，有重複執行風險（本例可重複注入或提取抵押品）。

| 情境 | 事件 | 狀態／動作 | 禁止 |
|---|---|---|---|
| 送出前任何失敗（讀取、確認、fail-closed、建構、模擬、signer 拒絕） | 各失敗事件 | `Refused`／`FailedBeforeSignature`；不簽或不送出；只有未簽計畫，無鏈上效果 | 不得跳過模擬或確認；不得退回預設金鑰 |
| signer 回簽名後驗簽失敗或公鑰不符 | `SignatureInvalid` | `SigningFailed`；不送出 | 不得把簽名寫入報告當成功；不得重試同一請求無限次 |
| `sendTransaction` 成功回 signature | `Submitted` | 進入 `Submitted`／`Confirming`，保存凍結 signed bytes、signature、blockhash expiry | 不得重建交易 |
| `sendTransaction` 回 duplicate／already processed／signature 已存在 | `DuplicateAccepted` | 視為同一 signature 已受理，轉查 status；不計為新送出 | 不得重簽新 signature |
| RPC timeout／connection reset／429／5xx／無回應（送出後） | `Ambiguous` | `SubmittedUnknown`；先查 `getSignatureStatuses`；若尚未見且 blockhash 未過期，Host 可在排程中重送**同一 signed bytes**（有界次數）；若 blockhash 已過期且查無鏈上紀錄→`Expired`／`Unknown` | 不得換 blockhash／重簽／重建／自動改送其他 RPC 端點 |
| 查得 status `processed`／`confirmed`／`finalized` | `StatusFound` | 依 commitment 推進；`finalized` 才標最終（若 policy 接受 confirmed 可標 confirmed 並註明未 finalized）；保存 slot | 不得因輪詢逾時把 already confirmed 當 failed |
| RPC 回 transaction error（preflight 或確認失敗） | `TransactionFailed` | `Failed`；記錄 error 與 signature（若已廣播）；可讓使用者決定新嘗試 | 不得自動重建新交易重試（重複注入／提取風險） |
| blockhash 過期且 signature 從未見於鏈上 | `Expired` | `NotConfirmed`（不宣稱 failed 或成功）；告知可能已丟棄；新嘗試需新確認 | 不得自動重簽 |
| 簽名後送出前 blockhash 過期 | `ExpiredBeforeBroadcast` | `NotConfirmed`；signed bytes 丟棄不送出 | 不得送出已過期簽名交易或自動重簽 |
| obligation 將被關閉 | simulate 顯示關閉、preview 警告；交易成功後 obligaton account 不存在、rent 退回 | 報告 `ObligationClosed` 及 rent 變更；下一次 deposit 需既有 obligation（P0 不 init） | 不得默默關閉而不在 preview 警告；不得把租退當收益承諾 |

`Confirmed` 定義：收到可信 RPC 對該 signature 的 `confirmed`／`finalized` 狀態且無 error；`Failed` 需有鏈上／模擬確證。所有不確定一律 fail-closed，不以超時猜測。

### 6.4 組件狀態機（表驅動）

新增 `components/write-transaction` 至少兩個任務狀態機（T1 以 `machine!` 宣告並做 bounded-exhaustive；事件名以 T1 contract 為準）：

**授權／確認任務**：

| 階段 | 接受事件 → 去向 |
|---|---|
| `Draft` | `IntentValid` → `Previewed`；`Rejected`（壞輸入／未支援／非 mainnet／金額越界／義務不符）→ `Refused`；`TargetRead { accounts, slot }` 失敗 → `Failed` |
| `Previewed` | `Confirmed { digest }` 匹配 → `Confirmed`；`Declined`／`Expired`／`DigestMismatch` → `Cancelled`／`NeedsPreview`；`TargetMismatch`／`StateChanged`／`BoundsExceeded` → `NeedsPreview` 或 `Failed` |
| `Confirmed` | 交給執行任務；`PlanChangedWithinBounds` → 保持 `Confirmed`（重新編譯但政策驗證）；`PlanChangedOutsideBounds` → `NeedsPreview`；任何終態不再接受確認 |

**執行任務**：

| 階段 | 接受事件 → 去向 |
|---|---|
| `Ready` | `PlanCompiled` → `Simulating`；`CompileFailed` → `FailedBeforeSignature` |
| `Simulating` | `SimulationPassed` → `AwaitingSignature`；`SimulationRejected` → `FailedBeforeSignature`；`SimulationChangedOutsideBounds` → `NeedsPreview` |
| `AwaitingSignature` | `IdentityMismatch` → `FailedBeforeSignature`；`SignatureReceived { sig, pubkey }` → 驗簽後 `Signed`；`SignerRejected`／`SignerUnavailable` → `FailedBeforeSignature` |
| `Signed` | `SubmitAccepted { signature }` → `Submitted`；`SubmitRejected`（明確 preflight／RPC 拒絕且未廣播）→ `FailedBeforeBroadcast`；`SubmitAmbiguous` → `SubmittedUnknown`；驗簽失敗已在事件前拒絕；`ExpiredBeforeBroadcast` → `NotConfirmed` |
| `Submitted` | `StatusConfirmed { slot }` → `Confirmed`；`StatusFailed` → `Failed`；`StatusAbsent`／`PollTimeout` → `SubmittedUnknown`；`DuplicateAccepted` → 留在 `Submitted` 並查 status |
| `SubmittedUnknown` | `StatusFound` → `Confirmed`／`Failed`；`ResendSameBytes`（Host 排程）→ `Submitted`；`ExpiredWithoutStatus` → `NotConfirmed`；`StatusAbsent` 留在 `SubmittedUnknown`；不允許 `SignAgain` 事件 |
| 終態 `Confirmed`／`Failed`／`FailedBeforeSignature`／`FailedBeforeBroadcast`／`NotConfirmed` | 無後續推進；新嘗試由新請求新狀態開始 |

**不變量**：同一執行狀態機只可接受一次 `SignatureReceived`（single-use）；`SubmittedUnknown`／`Signed` 不得再進入 `AwaitingSignature`／`Simulating`；任何 `SignAgain` 事件為缺格；所有狀態接受非本階段事件時保持原狀態並記錄契約錯誤（不寫金鑰、不送交易、不回顯輸入）。確認 digest 與 signer 公鑰在 `Confirmed` 後不可變。

### 6.5 終端確認與輸出

- 互動 TTY：先顯示完整 preview（精確值不截斷；JSON 模式 prompt 放 stderr／獨立 stream），要求輸入確認片語或 digest 後才進入簽名；不能預設 Enter／空白通過。
- 非互動／JSON：write 命令採兩階段：第一階段（preview）只讀鏈上狀態與 signer identity，輸出 preview JSON（含 digest）並結束，不簽名不送出；第二階段帶 `--confirm-digest <digest>` 執行，重新驗證 intent／bounds／digest 才簽名送出。stdout 只輸出一個 JSON 文件，prompt／錯誤在 stderr；錯誤時非零 exit code。
- 文字與 JSON 都由同一 `WriteReport` 投影；狀態、金額、簽名、slot、錯誤與下一步一致；無 ANSI 控制或終端寬度破壞精確值。

## 7　報告格式與安全錯誤

`WriteReport`（概念欄位，T1 定案 JSON schema 版本，建議沿用 `cli-output/v1` 的 command variant 或不破壞舊查詢的新版）：

| 欄位 | 內容 |
|---|---|
| `schemaVersion` / `command` / `operation` | 格式版本；`deposit-collateral`／`withdraw-collateral`；操作類別 |
| `wallet` / `network` / `signerPublicKey` | 確認目標 wallet（Base58）、`mainnet-beta`、signer 回傳公鑰（須相等） |
| `target` | market、obligation、reserve、mint、decimals、slot／snapshot、obligation owner 驗證 |
| `amount` | base units 整數字串＋exact decimal 字串＋單位（liquidity token 或 collateral cToken）；deposit 另列 requested vs actual vs minted collateral；withdraw 另列 collateral vs expected liquidity（floor）與 bounds |
| `previewDigest` / `attempt` | 確認 digest；attempt 編號（新確認才遞增） |
| `status` | `preview`／`confirmed`／`failed`／`not_confirmed`／`unknown`／`refused`／`needs_preview`／`simulation_failed` 等固定枚舉 |
| `signature` / `slot` / `confirmedAt` / `expiresAt` | 簽名（公開）、確認 slot／時間、blockhash 到期估計；未簽時缺省不造假 |
| `fee` / `rent` / `quote` | 估計與實際（已知才填）；bounds、單位、來源、未知原因、obligation 關閉與 rent 退回 |
| `warnings` / `issues` / `nextAction` | 不可逆、obligation 將關閉、LTV／健康風險、queue／cap／farm 拒絕原因、未證項與明確下一步；錯誤用固定 `WriteErrorCode`，不回顯原始敏感輸入 |

安全錯誤碼（固定、可由測試斷言）：`UnsupportedOperation`、`UnsupportedNetwork`、`InvalidAmount`、`AmountOutOfBounds`、`InsufficientAmount`、`ObligationNotFound`、`ObligationOwnerMismatch`、`ObligationMarketMismatch`、`ReserveNotFound`、`ReserveMarketMismatch`、`ObligationInitUnsupported`、`ObligationStale`、`ReserveStale`、`ReserveObsolete`、`ReserveVersionMismatch`、`ReserveEmergencyMode`、`SourceTokenAccountMissing`、`DestinationTokenAccountUnavailable`、`DepositLimitExceeded`、`WorseLtvBlocked`、`WithdrawWouldViolateHealth`、`InsufficientLiquidity`、`WithdrawQueueRequired`、`WithdrawalCapReached`、`CollateralStakedInFarm`、`SimulationFailed`、`TransactionTooLarge`、`BlockhashExpired`、`ExpiredBeforeBroadcast`、`BoundsExceeded`、`SignerUnavailable`、`SignerIdentityMismatch`、`SignerDenied`、`WrongPassphrase`、`KeyUnreadable`、`KeyPermissionRejected`、`OpenSslUnavailable`、`OpenSslUnsupported`、`ConfirmationRequired`、`ConfirmationDigestMismatch`、`ConfirmationExpired`、`SubmitRejected`、`SubmitUnknown`、`NotConfirmed`、`ObligationClosed`（報告事件）。錯誤字串不可包含 passphrase、私鑰 hex／base58、原始 keypair JSON、未過濾 OpenSSL stderr 或敏感輸入原文。

## 8　測試與驗收策略

依 2026-12-16 董事長測試方法：預設測試不能以 sleep／真時鐘／輪詢／真實逾時做正確性預言；真網路、真金鑰與主網只作獨立 opt-in 量測或手動驗證。各層證明：

| 位置 | 測試方法與預言來源 |
|---|---|
| data | 建構子拒絕（非法地址、零／溢位金額、未知 enum、超長訊息）；序列化往返；`compile_fail` 防止內部型別外洩。 |
| components `write-transaction` | 以表格窮舉意圖驗證、確認 digest 變異（改 market／obligation／reserve／mint／金額／signer／bounds／政策版本／過期）、狀態機所有可達邊界與缺格（bounded exhaustive，合併行為等價狀態但保留失敗事件序列）、單次簽名與不重簽不變量；以 scripted 任務回覆驅動，virtual clock 不在狀態機內。 |
| plugins `solana-tx` | 交易序列化／反序列化向量（legacy/v0/ALT、canonical 排序、大小界限 1,232、短簽名、未知程式拒絕、account meta 驗證、digest）；以固定帳戶資料核對 program id／discriminator／帳戶順序／PDA。 |
| plugins `klend`（擴充 collateral） | 固定／錄製公開 KLend 帳戶資料回放＋手算向量：兩個範例 obligation 的 deposit／withdraw plan（含 obligation 有／無 borrows、目標 reserve 已在／未在 obligation deposits、referrer 有／無、oracle 帳戶、referrer token state padding）；帳戶 owner／market／reserve／mint 錯誤；deposit rounding 向量（requested → minted collateral floor → actual liquidity ceil ≤ requested，含 dust、零、u64 邊界）；withdraw rounding（collateral → liquidity floor）；deposit limit、withdraw health／LTV／max withdraw、`InsufficientLiquidity`、`WithdrawCapReached`、`CollateralStakedInFarm`、obligation 關閉條件、`ObligationNotFound`／owner mismatch、`initObligation` 不支援；交易大小超限／LUT；故障注入不連網。 |
| plugins `signer-client` / `openssl-signer` / `host/signer` | fake socket server 驗協議 frame、錯誤碼、逾時、惡意 frame、peer UID 檢查（平台可測時）；openssl signer 測試在暫存目錄執行時生成 Ed25519 加密 PKCS#8 測試金鑰與隨機 passphrase（不進版本庫、不進 fixture），驗證加解密／錯誤 passphrase／權限拒絕／symlink 拒絕／零化路徑；簽名對 message 驗證；OpenSSL 不存在／版本探測失敗／子程序逾時以注入埠或替代執行檔模擬，fail closed。**不得使用真實金鑰、真實 passphrase、OS keychain、或提交任何私鑰向量。** |
| plugins `tx-submit` | 注入 `SolanaRpcTransport`，以腳本回覆測試 blockhash／simulate 成功與失敗／send accepted／duplicate／already processed／timeout／429／500／status processed/confirmed/finalized/error；重試由 Host 排程測試，確認只重送同一 bytes。 |
| plugins `terminal` | 文字與 JSON 同一 `WriteReport`／`Preview` 投影；確認輸入拒絕空白／錯誤 digest／非 TTY；敏感資料不出現在 stdout/stderr；每種狀態與錯誤碼輸出；obligation 關閉警告。 |
| host `cli` | 表驅動順序、值傳遞、唯讀命令不初始化 signer／tx-submit；寫入命令完整離線流程（fake signer socket、scripted RPC、virtual clock、暫存 config／signer dir）覆蓋兩個範例 obligation 的 deposit／withdraw 成功與每個 fail-closed 終態；CLI 不讀金鑰邊界測試（cargo tree／binary symbol／source scan／fake request 無 key path／無秘密輸出）；Signer Host 獨立程序整合測試（有 openssl 時執行，測試生 ephemeral key；缺 openssl 明確失敗不靜默跳過）。 |
| 全局 | 每個 PR 執行 `cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`；既有唯讀 R1–R8 與 contract/suite 保持通過。 |

**主網與 opt-in 政策**：

- 預設 `cargo test` 完全不連網、不簽真交易、不讀取任何真實金鑰或 passphrase；CI 沒有真金私鑰。
- 可選 `#[ignore = "requires network; opt in ..."]` 主網 **模擬** smoke：使用者手動以 `KAMINO_RUN_MAINNET_SMOKE=1` 執行，只讀公開錢包／obligation／reserve 帳戶與 RPC 建立未簽交易並 `simulateTransaction`（不簽名、不送出），不進 CI、不作發布門檻；只作觀察，不設價格／延遲 parity 門檻。
- 實際主網寫入（真簽名、真送出）不是自動化測試：只由使用者手動以自己 signer 執行、明確確認、建議先用小額或模擬驗證。CLI 不提供背景／排程自動送出；worker／agent 不得在測試或 CI 中執行。
- 主網寫入風險：私鑰外洩、passphrase 弱或被猜中、假 RPC 回應、錯誤 market／obligation／reserve／mint／金額、LTV／健康誤判、清算風險、提取令 obligation 被關閉、流動性或 cooldown、競價與 MEV、交易卡住／未知、重複注入或提取、租金損耗、程式升級或 IDL 漂移、簽名器行程被同 UID 惡意程式操控。人為門檻：預設沒有 signer、必須明確提供 signer socket／啟動 signer、每次交易完整 preview＋二次確認、費用／租金／quote 上限、未知狀態不自動重簽、signer 端每次 passphrase 或使用者確認（依 §10 決策）。任何降低門檻（如 `--yes`、自動快取、背景簽名）須由董事長另行裁決。

## 9　可組合性、局部保證與取捨

| 設計提案 | 另一條路與代價 | 局部保證／驗收證據 |
|---|---|---|
| CLI Host 與 Signer Host 分成兩個獨立執行檔與 Unix socket，簽名只在 Signer Host | 同行程插件較易實作但 CLI 記憶體持鑰；CLI 直接啟 openssl 子程序需 CLI 持金鑰路徑與 passphrase，難證不讀金鑰 | 相依樹／符號檢查＋協議測試＋行程邊界測試＋權限檢查 → CLI 不讀金鑰（§5.4） |
| 確認綁定不可變意圖與 bounds，簽名綁定凍結交易 bytes | 綁定整筆未簽交易 digest 則每換 blockhash 都要重新確認；只綁 intent 不檢查重建交易可能被調包 | 組件窮舉意圖／digest 變異；Execute 前重新驗證 plan 在 bounds 內；不在 bounds 內回 `NeedsPreview`；signer 只簽模擬後 bytes |
| 本地 canonical TransactionPlan 唯一 builder，KTX 僅解碼驗證 adapter／目前不用 | 只靠 KTX 快但無 obligation 參數且不能證明內容／金額；本地 builder 需明確 layout／帳戶測試 | 交易序列化向量＋plan golden＋解碼對照＋未知程式拒絕；KTX 不支援指定 obligation 且不簽 opaque |
| 簽名後只重送同一 signed bytes，不明結果不重簽 | 自動重建新交易可減少失敗但可能重複注入／提取 | tx-submit 與執行狀態機故障矩陣；`SignAgain` 為缺格；scripted RPC 證明 single signature／duplicate／timeout／expired 終態 |
| P0 只 KLend collateral deposit/withdraw，V2 canonical，farm／queue／initObligation fail closed | 一次做全部產品範圍大、LUT／DEX／farm 帳戶與未證語意多；farm／queue 需更多官方證據 | 每個操作在同一 transaction component 下獨立 plugin／fixture；P0 拒絕不支援狀態，P1 可另案擴充；本輪不引入 Earn/Farms/Liquidity |
| 測試用執行時產生的測試金鑰與 scripted 埠 | 把真金鑰或固定私鑰測試向量放進 fixture 方便，但違反秘密政策且可能被誤用 | 測試掃描確認 repo 無私鑰／passphrase；openssl 測試動態產生金鑰；預設測試零網路；opt-in 只模擬 |

**全局保證**（待實作驗證）：

1. 意圖／確認／簽名／送出邊界：任何未被確認界限覆蓋的交易內容變化都無法到達 signer；任何重送都不產生新 signature；任何未證實的鏈上結果都不標 confirmed。
2. 金鑰隔離：CLI／Host 的可執行檔與相依閉包不含 OpenSSL／金鑰解析；金鑰只在 Signer Host／其 OpenSSL 子程序；秘密不出現在設定、日誌、輸出或版本庫。
3. 五層分離：協議 plugin 只輸出 canonical plan，組件只做確認與執行政策，Host 只表驅動接線；更換簽名 provider（OpenSSL／硬體）或 RPC 來源不改變確認與冪等規則。
4. 唯讀零回歸：write 任務不進入唯讀命令表，binding store 不變；既有查詢測試與輸出合約保持。

## 10　待董事長決定與未決風險

1. **Signer 部署形態**（§5.3）：A 獨立本地 Signer Host + Unix socket（建議，可證明 CLI 不讀金鑰）／B in-process 插件（同一行程）／C CLI 直接啟 openssl 子程序。改變此項會改變威脅模型與可驗收邊界。
2. **Passphrase 提供／快取**（§5.2）：A 每次簽名由 Signer Host TTY／fd 輸入、不快取（建議）／B Signer Host agent 解鎖後於記憶體快取，設 idle timeout／lock／零化／C 外部憑證或硬體錢包。
3. **硬體錢包**：是否 P0 起保留同一 signer protocol 的 provider 欄位與錯誤碼（只設計、不實作，建議），或完全延後；是否要求 P1/P2 實作 Ledger／Trezor 等。
4. **`initObligation`**：P0 只支援既有錢包 obligation，不自動建立；是否把 `initObligation` 放 P1（需 `owner_user_metadata`、tag／id／seed 驗證、租金/PDA；只建立空 obligation），或永久不在本工具範圍？建議 P0 不做，P1 另案評估。
5. **提款輸入語義**：A 建議（protocol-native collateral cToken base units，另有 `--all`；preview 同時顯示 expected liquidity floor 與 bounds）／B 支援以 underlying liquidity token base units 指定，需定義 conversion／rounding 方向與 bounds（不能默認）。
6. **主網真實寫入門檻**：是否永遠只作手動、每次確認＋passphrase／簽名器端確認；是否在 P0 後段允許使用者手動小額真主網驗證（非 CI、非發布門檻），由董事長決定。本計劃建議不允許自動化或背景寫入，保留未來另行裁決。
7. **KLend V1 相容**：P0 只建 V2 綜合指令（官方 SDK 預設）；V1 僅用於理解／向量對照，不簽 V1。若董事長要求支援 V1 舊路徑（其 `check_refresh_ixs!` 要求更嚴格的前置指令順序），需另加任務與測試。

## 11　來源清單

- `vendor/klend/programs/klend/src/lib.rs`、`handlers/handler_deposit_reserve_liquidity_and_obligation_collateral.rs`、`handlers/handler_withdraw_obligation_collateral_and_redeem_reserve_collateral.rs`、`handlers/handler_init_obligation.rs`、`handlers/handler_refresh_obligation_farms_for_reserve.rs`、`lending_market/{lending_checks,lending_operations,withdrawal_cap_operations}.rs`、`state/{obligation,reserve,lending_market,types}.rs`、`utils/{macros,refresh_ix_utils}.rs`。
- `vendor/klend/libs/klend-interface/src/instructions/{deposit,withdraw,refresh,obligation}.rs`、`helpers/{deposit,withdraw,common,info}.rs`、`pda.rs`、`util.rs`、`errors.rs`。
- `Kamino-Finance/klend-sdk`：`src/idl/klend.json`、`src/classes/action.ts`（`buildDepositTxns`、`buildWithdrawTxns`、`getWithdrawCollateralAmount`、`getFarmAccountsForReserve`）。
- KTX OpenAPI：`https://api.kamino.finance/ktx/documentation/json`（2026-12-18 查閱 `/tmp/kamino-research/ktx-openapi.json` 約 47 KB；`/ktx/klend/deposit`、`/ktx/klend/withdraw` 必填欄位只有 wallet／market／reserve／amount，沒有 obligation）。
- 文件：`https://docs.kamino.com/build/developers/borrow/operations/withdraw.md`、`deposit.md`、`https://docs.kamino.com/curators/markets/withdrawal-queue.md`、`https://docs.kamino.com/learn/borrow/managing-a-loan.md`。
- 本機 OpenSSL 4.1.1 實測（§2.1、§5.2）；測試金鑰於 `/tmp` 生成後刪除，未寫入 repo 或記憶檔。
