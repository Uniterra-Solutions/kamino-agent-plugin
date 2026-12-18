# Kamino Agent Plugin｜KLend Obligation 抵押品注入與提取（需求草案）

## 問題與目的

現有 CLI（`bind`、`view`、`unbind`、`query`）是唯讀的錢包地址綁定與持倉查詢工具；原 `plans/20261217T1514Z-wallet-positions` 明定不含交易建立及發送。董事長澄清本次主要目的是：

> 支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」——即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn vault withdraw、Farms stake 或 Liquidity。

「stake」按董事長澄清理解為**抵押品注入（collateral deposit）**，不是 Kamino Farms 的質押。本計劃只做架構設計，**本輪不實作交易功能、不改 main、不改版本號**；stage 保持 `draft`，未經董事長批准不開始實作。

董事長另有兩項方向，本計劃保留並納入：

1. **OpenSSL 加密私鑰儲存**：私鑰以 OpenSSL 支援的加密格式保存，評估安全解密、Ed25519 簽名、passphrase 提供方式與零化。
2. **CLI 不讀取金鑰就送交易**：「CLI 不讀金鑰」必須是可測試、可證明的邊界：CLI／Host 只建立未簽交易，把待簽訊息交給獨立 Signer Host，取回簽名後再送出；金鑰只在 Signer Host 記憶體短暫存在。

本計劃 requirement owner 是產品規劃司司長、architecture owner 是架構設計司司長、implementation owner 是軟件開發司司長。既有唯讀計劃的 R1–R8、P 與輸出契約保持不變。

## 董事長已決定的事項（2026-12-18）

以下選項已由董事長定案；本計劃按此定稿，不再列為待決：

1. **Signer 形態**：獨立本地 Signer Host＋Unix domain socket（選項 A）。CLI／Host binary 不連結 OpenSSL、不含金鑰路徑或 passphrase；只連 socket、送未簽訊息 bytes、收簽名後本地驗簽再送出。
2. **Passphrase 政策**：Signer Host 記憶體快取解鎖（選項 B）。由 Signer Host 經 TTY 或繼承 fd 解鎖一次，於記憶體快取已解鎖 Ed25519 金鑰，設 idle timeout／lock，鎖定、逾時、結束時零化；passphrase 不經 CLI、不落盤、不入 shell history／args／env／日誌。
3. **`initObligation`**：P0 支援。`deposit-collateral` 在目標 market **沒有**任何 wallet-owned obligation 時，可於同一交易自動建立新的 Vanilla obligation 再存入抵押品；**preview 必須清楚顯示將建立新 obligation、PDA、tag/id、UserMetadata（如需）及 rent，並經明確二次確認**，不得默默建立。`withdraw-collateral` 只處理既有 obligation，不建立新 obligation。兩個既有 obligation 的示例錢包（market `7u3He…` 與 `Btu883…`）仍走不建立新 obligation 的路徑。
4. **Withdraw 金額輸入語義**：collateral cToken base units＋`--all`（選項 A）；preview 同時顯示預估收到的 underlying liquidity（floor）與 bounds。
5. **主網真實寫入門檻**：P0 只允許手動 opt-in 主網 **模擬**（不簽名、不送出）；**不允許 P0 真主網寫入**，真實寫入留待日後另行批准（選項 A）。
6. **硬體錢包**：Signer protocol 自 P0 起預留同一協議的 provider 欄位與錯誤碼（`provider=openssl|hardware`；例如 `SignerProviderUnsupported`／`HardwareSignerUnavailable`），只設計不實作。

## 使用者與情境（提案）

目標錢包與 obligation 是操作對象，不硬編碼任何錢包或市場。目前測試錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r` 有兩個 obligation：`FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`（market `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`）與 `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`（market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`）；計劃須支援任何已綁定錢包及其既有或新建 obligation，測試須覆蓋這兩個市場範例，以及一個在目標 market 沒有 obligation 的錢包案例。

1. **抵押品注入（deposit collateral，既有 obligation）**：使用者提供 market、reserve 與要存入的 SPL token 數量（base units）。CLI 讀取該 market 的 wallet-owned obligations 與 reserve／token accounts：若 `--obligation` 指定既有 obligation，或該 market 恰有一個 wallet-owned obligation，則使用它；若該 market 有多個 obligation 而未指定，拒絕（`MultipleObligationsInMarket`）要求 `--obligation`，不猜測。preview 顯示錢包、網路、market、obligation（existing）、reserve、mint／decimals、要求存入的 token 數量、實際會存入的 token 數量、預估鑄造的 collateral cToken 精確數量、費用與 rent（如果需要建立 ATA；deposit 來源 ATA 須存在）、refresh 指令與風險；經二次確認、模擬成功才把未簽訊息交給 signer，取回簽名後送出並回報。
2. **抵押品注入（自動建立新 obligation）**：若目標 market 的完整掃描證明**沒有任何 wallet-owned obligation**（且使用者未指定不存在的 `--obligation`），CLI 規劃在同一交易建立新 obligation 再存入。preview 必須明列：將建立新的 Vanilla obligation（`tag=0, id=0`）及推導出的 PDA、是否同時建立 `owner_user_metadata`（錢包首次使用 KLend）、`USER_METADATA` 與 `OBLIGATION` 的 rent 金額、來源（錢包 SOL）、交易費、全部指令次序（`initUserMetadata` 如需要、`initObligation`、refresh、`deposit` V2）、以及新 obligation 將被記錄在報告。經明確二次確認、模擬成功才簽名；建立與存入在同一交易原子完成，任何一步失敗整筆不生效。不得默默建立。
3. **抵押品提取（withdraw collateral）**：使用者提供既有 wallet-owned obligation、market、reserve 與要提取的 collateral cToken 數量（或 `--all`）。CLI 顯示 collateral 數量（base units／cToken decimals）與預估收到的 underlying token 數量（floor 及 bounds）、提取後預估 LTV／健康狀況、market／obligation／reserve／mint、費用與 rent。經二次確認、模擬成功才簽名送出。若提取會令 borrow health／LTV 不合格、reserve 可用流動性不足、有 withdraw queue／cap 限制、collateral 目前 staked 在 farm 而未能直接提取，一律 fail closed，報清楚原因且不簽名。`withdraw-collateral` 不自動建立 obligation。
4. **失敗與拒絕**：未綁／未提供 signer、signer 未解鎖／鎖定、signer 公鑰與確認錢包不符、obligation 不屬於錢包或 market 不符、reserve 不屬於 market、`--obligation` 指定的帳戶不存在、完整掃描無法證明零個 obligation、多個 obligation 未指定、指定 market 不存在、PDA 已被佔用、UserMetadata 毀損、SOL 不足以支付 rent、reserve 處於 emergency／obsolete／版本不符、金額為零或溢位、模擬失敗、signer 拒絕、送出結果不明等，都有固定原因與下一步；不簽名、不送出，不改 binding。
5. **唯讀命令不變**：`bind`、`view`、`unbind`、`query` 的行為、輸出與零簽名／零發送保證完全保留。

## 範圍

### P0（首版只做這兩個 KLend lending 抵押品操作）

| 操作 | 目標 | 協議指令（vendor/klend 核實） | 說明 |
|---|---|---|---|
| **抵押品注入** | 既有 wallet-owned KLend obligation（`--market` 可加 `--obligation` 選擇）或該 market 沒有 obligation 時依規則自動建立新 Vanilla obligation；指定 reserve（`--reserve`）；SPL token base units | 既有 obligation：`depositReserveLiquidityAndObligationCollateralV2(liquidity_amount: u64)`＋`refreshReserve`（obligation 涉及的全部 deposit／borrow reserves 與目標 reserve）＋`refreshObligation`＋`ComputeBudget`。新建 obligation：同一交易內 `initUserMetadata`（若 owner user metadata PDA 不存在）→ `initObligation(tag=0, id=0, seed1=seed2=default)` → `refreshReserve`（目標 reserve）→ `refreshObligation`（空 remaining accounts）→ `depositReserveLiquidityAndObligationCollateralV2`；全部同一交易原子完成 | 只支援合法確認錢包；支援任何已綁定錢包。**新建 obligation 只限目標 market 完整掃描證明零個 wallet-owned obligation、且未提供 `--obligation` 時**；只建立 **Vanilla `tag=0, id=0`**，P0 不支援指定其他 tag/id/seed；已有 1 個用該 obligation；已有 >1 個必須以 `--obligation` 指定；指定 `--obligation` 必須存在（不存在即拒絕，不自動在指定地址建立）。preview 必須明示建立新 obligation 及 rent 並經二次確認。金額輸入 SPL liquidity base units；preview 顯示 requested、protocol 實際存入（≤ requested）、精確 minted collateral。 |
| **抵押品提取** | 既有 wallet-owned obligation（`--market`＋`--obligation`，或 market 恰有一個時自動解析）；指定 reserve；輸入 collateral cToken base units 或 `--all` | `withdrawObligationCollateralAndRedeemReserveCollateralV2(collateral_amount: u64)`＋前置 refresh；必要時建立目的地 liquidity token ATA（rent 明示）；`ComputeBudget` | 從 obligation 移除 collateral、贖回 reserve liquidity 到錢包 ATA。`withdraw` **永不建立 obligation**：market 沒有 obligation 即拒絕；有多個 obligation 未指定即拒絕。金額語義為 **collateral cToken base units**（或 `--all`＝目前 deposited amount）；preview 同時顯示 collateral 與預估收到的 liquidity（floor 及 bounds）。fail closed 條件見 R7。全部提取且無 borrows 時 KLend 會關閉 obligation 並退 rent；preview 明示。 |

**P0 明確不做**：borrow、repay、leverage、Multiply、loop、swap；KLend 提款佇列的 enqueue／cancel／withdraw queued；obligation collateral 的 farm 質押／unstake（偵測到即 fail closed）；reward harvest／claim；KTX 直接簽名；批次交易；任意 instruction builder；非 Vanilla（其他 tag／seed／id）的新 obligation 建立；在已有 obligation 的 market 自動建立第二個 obligation（需明確指定機制留待 P1／未來）。

### 已由 P0 移出（依董事長澄清）

- **Earn Vault（KVault）withdraw**：不是本次主要目的，由 P0 移出；可列未來 P1／不支援。
- **Farms stake／unstake／withdraw-unstaked**：董事長澄清的「stake」是抵押品注入，不是 Farms staking；全部由 P0 移出。
- **Liquidity strategy withdraw-all**：由 P0 移出，列未來 P1／不支援。
- **KLend reserve 單純 cToken redemption（無 obligation）**：由 P0 移出；P0 只透過 obligation collateral withdraw 贖回。可列未來 P1／不支援。
- Deposit（普通存入 reserve 不進 obligation）、borrow、repay、Multiply、Omni、private credit、swap／limit order、KMNO 治理質押、reward harvest、delegated farm stake、提款佇列入隊、部分 Liquidity withdraw、非 mainnet-beta 寫入、P0 真主網寫入、硬體錢包實作（只預留協議欄位／錯誤碼）。

**重要限制**：任何鏈上確認的交易不可撤回。KLend collateral 是借貸抵押品；提取會降低 collateral 與 LTV 空間；注入會增加抵押品但可能受 obligation 的 elevation group／max reserves as collateral／LTV 規則限制；新 obligation 建立會消耗錢包 SOL 作 rent（`USER_METADATA_SIZE + 8 = 1032` bytes 如需要，`OBLIGATION_SIZE + 8 = 3344` bytes），rent 退回只在 obligation 被關閉時。Farm 質押的 collateral 不能直接以此 P0 路徑提取，必須 fail closed；提款佇列／cap 限制不做自動入隊或繞過。

## 優先次序

| 次序 | 使用者可以完成的事 | 驗收 |
|---|---|---|
| 1 | 在不讀取私鑰的前提下，預覽並明確確認 KLend obligation 的抵押品注入（既有或新建 obligation）或提取 | R1–R6 |
| 2 | 先模擬，建立失敗／health／LTV／流動性／queue／cap／farm 不合格即 fail closed；簽名後安全送出與確認 | R7–R9 |
| 3 | 全部預設測試離線，金鑰與 passphrase 不落地、不入庫；主網只 opt-in 模擬（不真寫入） | R10–R12 |

## 驗收條件

以下 R1–R12 為本計劃自成一組的候選驗收，不是 `20261217T1514Z-wallet-positions` 的 R1–R8；既有唯讀 R1–R8 仍須保持通過。

| 編號 | 前提與操作 | 判定方式 |
|---|---|---|
| R1 | 既有 bind／view／unbind／query；呼叫範圍外操作（Earn withdraw、Farms stake、Liquidity withdraw、borrow/repay、非 mainnet-beta、P0 真主網寫入） | 唯讀命令的輸出、JSON、規則與零簽名／零發送不變。範圍外操作與非 mainnet／P0 真主網寫入在讀取 signer、模擬、簽名、送出前以固定錯誤拒絕，零網路寫入請求。 |
| R2 | 以 fake signer 與假金鑰目錄執行寫入命令；嘗試把私鑰、passphrase、keystore 路徑內容放進 CLI 參數、環境變數、binding store、設定或輸出 | CLI／Host binary 的相依樹與原始碼不含 OpenSSL 金鑰解析或私鑰型別；send 流程不接受私鑰、passphrase 或加密錢包路徑，只接受 signer 連線位置。binding 設定、JSON、文字、日誌、錯誤與行程列表均無私鑰或 passphrase。測試金鑰與 passphrase 只在執行時於暫存目錄產生，絕不進版本庫或 fixture。Signer Host 解鎖快取、idle timeout／lock／零化行為符合 architecture §5。 |
| R3 | 對 deposit（既有 obligation／新建 obligation）與 withdraw 生成 preview，顯示錢包、網路、market、obligation（existing 或 will-create＋PDA/tag/id）、reserve、mint／decimals、精確數量與單位、預估 collateral／liquidity、fee／rent（含 UserMetadata／Obligation／ATA）、refresh／init 指令、健康／風險警告；之後分別改錢包、market、obligation、create 旗標、reserve、mint、金額、收款人、signer、加未知 instruction、過期或取消確認 | preview 欄位齊全；未知估值不顯示為 0。確認綁定不可變意圖、目標、create-obligation 決策與 PDA／tag／id、金額、bounds、rent 上限、signer 公鑰與政策版本；任何實質變動（包括由 existing 變成 create 或相反）使確認失效並要求重新確認。取消、無 TTY 且未提供正確確認 digest、過期確認均不簽名、不送出。文字與 JSON 語意一致。不得默默建立新 obligation。 |
| R4 | 測試 deposit／withdraw 的 0、1、u64 最大、超過餘額／obligation deposited、缺小數、不同 decimals、最大可提取、rounding 邊界 | deposit 輸入 SPL liquidity base units：protocol 以 `collateral = floor(requested × supply / total_liquidity)` 鑄造，實際存入 `actual_liquidity = ceil(collateral × total_liquidity / supply) ≤ requested`；preview 顯示 requested、actual（≤ requested）、exact minted collateral（cToken base units／decimals）與 dust，無浮點數。withdraw 輸入 collateral cToken base units（`--all` 取目前 obligation deposited amount）；protocol 以 `liquidity = floor(collateral × total_liquidity / supply)` 贖回；preview 顯示 collateral、expected liquidity（floor）與 bounds。零、溢位、超出餘額、超出 deposited、u64::MAX 魔數皆拒絕。 |
| R5 | 以示例錢包兩個既有 obligation、以及無 obligation 錢包測試目標選擇與建立規則：`--obligation` 給既有／不存在／他人／錯 market；market 零個／一個／多個 obligation；完整掃描成功零個 vs 掃描失敗／截斷／缺 slot；market 不存在；預設 Vanilla PDA 已存在／被佔用；owner_user_metadata 存在／不存在／毀損 | `--obligation` 指定時必須存在且 owner/market 正確；不存在即 `ObligationNotFound`，不自動在指定地址建立。未指定時：完整掃描證明 0 個 wallet-owned obligation → deposit 可規劃建立 Vanilla `tag=0, id=0`；恰 1 個 → 使用該 obligation（示例錢包兩個 market 各一，走 existing 路徑，不建立新 obligation）；>1 個 → `MultipleObligationsInMarket` 要求 `--obligation`；掃描失敗／截斷／缺 slot → `ObligationDiscoveryIncomplete` 絕不當成 0。withdraw 在 0 個 obligation 時拒絕（永不建立）。PDA 已被佔用 → `ObligationPdaOccupied`；UserMetadata 毀損或不符 → 拒絕；支援任意已綁定錢包，不硬編碼地址。 |
| R6 | 對既有 obligation 與新建 obligation 的 deposit，以及 withdraw，以固定帳戶資料建立 canonical `TransactionPlan`，拆解並逐一核對指令與帳戶 | 既有 obligation：使用 V2 綜合指令＋refresh reserves＋refresh obligation（deposit／borrow reserves、referrer token states）。新建 obligation：同一交易依序 `ComputeBudget`、`initUserMetadata`（若 owner_user_metadata PDA 缺失；`user_lookup_table=default` 不建 LUT；accounts：owner、fee_payer、user_metadata PDA、optional referrer 佔位、rent sysvar、system program）、`initObligation`（args tag=0/id=0；accounts：obligation_owner、fee_payer、obligation PDA、lending_market、seed1=default、seed2=default、owner_user_metadata、rent sysvar、system program）、`refreshReserve`（目標 reserve）、`refreshObligation`（空 remaining accounts）、`depositReserveLiquidityAndObligationCollateralV2`；全部原子同一交易，任何一步失敗整筆回滾（不留半建立 obligation）。核對 program id（KLend）、discriminator、args、帳戶順序／signer／writable、PDA（obligation PDA `[tag, id, owner, market, seed1, seed2]`；user metadata `["user_meta", owner]`；reserve PDAs）、obligation 與 reserve 關聯、refresh_obligation remaining accounts、V2 optional farm placeholder 與 farms program。拒絕未知程式、額外指令、錯誤 mint／owner、缺失帳戶。交易大小 ≤ Solana 1,232 bytes（v0＋ALT；超限不拆交易、fail closed `TransactionTooLarge`）；序列化／反序列化固定向量。KTX opaque base64 不得直接簽名；KTX klend deposit／withdraw 無 obligation 參數，P0 不用於建構交易。 |
| R7 | 以 scripted RPC 模擬 deposit（既有／新建）與 withdraw，涵蓋成功、initUserMetadata／initObligation 失敗、PDA 已被佔用、SOL 不足 rent、deposit limit／LTV 變差、health／LTV 超限、withdraw 超額、reserve 可用流動性不足、withdraw queue 或 withdrawal cap、collateral staked 在 farm、reserve stale／emergency／version、價格不可得、blockhash 過期、quote 超出 bounds | 簽名前必定模擬；所有以下情況 fail closed、固定原因、不簽名、不送出：obligation 建立失敗（PDA occupied、UserMetadata 衝突／毀損、rent 不足、simulation err）且交易不生效；borrow health／LTV 不合格或模擬回 `WithdrawTooLarge`／`WithdrawTooSmall`／`MaximumWithdrawValueZero`／`NetValueRemainingTooSmall`／`LiabilitiesBiggerThanAssets`／`WorseLtvThanUnhealthyLtv`；reserve `freely_available_liquidity_amount` 不足以支付預計 liquidity 或排隊中的 `queued_collateral` 使可用額不足（`InsufficientLiquidity`）；withdrawal cap 已滿（`WithdrawalCapReached`）；collateral 目前 staked 在 farm（`reserve.farm_collateral != default` 或 obligation farm user state 有 active stake）；reserve／obligation stale 或價格狀態不合格；simulate err／log error。不自動入隊、不自動 unstake farm、不在指定 `--obligation` 地址建立 obligation、不在 deposit 以外操作建立 obligation。超過 preview bounds 需重新確認。 |
| R8 | 以 fake signer 與隔離 signer 測試程式檢查簽名呼叫 | signer 只收到待簽完整訊息 bytes（及必要版本／digest），只回 Ed25519 簽名與 signer 公鑰；Host 驗簽、確認公鑰等於確認錢包。每次簽名請求只簽一次；digest 不符、簽名驗證失敗、signer 公鑰不符、signer 鎖定／拒絕／不可用均不送出。簽名以前 blockhash 過期可在同一確認 bounds 內重建重模擬；簽名後、送出前過期不得送出或重簽，報 `ExpiredBeforeBroadcast`，新嘗試需新確認。 |
| R9 | 送出後模擬 accepted／duplicate／already processed、processed／confirmed／finalized、timeout、429、connection reset、dropped、blockhash expired、RPC 不明 | 簽名後 signed bytes 凍結；重試只重送同一份已簽 bytes，並先查 `getSignatureStatuses`；不得重簽或重建後自動重送。鏈上確認才標 confirmed；逾時／不明／expired 且未證實失敗報 `unknown`／`not_confirmed`，提供 signature 與下一步；成功時報告 slot、created obligation（如適用）與 rent 變更；新的嘗試需新確認。 |
| R10 | 全部預設測試與 CI；另檢查 opt-in 主網流程 | 預設測試全程離線，所有 RPC、帳戶資料、交易、時間、signer 以 scripted double／fake／可注入時鐘提供；無真網路、真金私鑰、真實 passphrase、OS keychain 存取。測試金鑰與 passphrase 只可在測試執行時於私有暫存目錄動態產生，測試後刪除；絕不進版本庫或 fixture。主網只允許手動 opt-in、`#[ignore]` 的 **模擬**（`KAMINO_RUN_MAINNET_SMOKE=1`；不簽名、不送出）；**P0 不允許真實主網寫入**（不提供真送出測試／手動流程）；真實寫入須日後另行批准。 |
| R11 | 五層依賴與狀態機窮舉測試；既有唯讀測試與 binding store 測試 | 元件不命名插件；插件互不依賴，只讀 data／task-contract；Host 只透過任務狀態機傳值與啟動，不直接呼叫純函數；計時、重試、退避在 Host 狀態機外；沒有寫入 journal 或第二份設定真相。binding store 完全不改；所有唯讀測試與 contract 保持通過。 |
| R12 | 每個終態與失敗路徑輸出文字及 JSON；檢查欄位與退出碼 | `WriteReport` 包含 schema version、命令、操作、錢包、網路、market／obligation／reserve、obligation 動作（`existing`／`created`，含 created PDA、tag/id、是否建立 user metadata、rent lamports）、資金 mint／decimals、精確 collateral／liquidity 數量與單位、signature（若已簽）、status、slot／時間、fee／rent、warnings、fixed error code 與 next action；文字與 JSON 同義。任何路徑不回顯私鑰、passphrase 或敏感輸入；失敗不 panic；未證實不宣稱完成。 |

## 限制與驗證

- **本輪只交付架構文件**：本 PR 不含可執行交易功能、不改 main、不改版本號。R1–R12 是未來實作與驗收依據。
- **P0 不允許真主網寫入**：預設驗收使用固定／錄製公開帳戶資料、交易雜湊向量與手動 opt-in 主網 **模擬**（不簽名、不送出）。任何未來真實主網寫入須另行批准並另立計劃／門檻；不進 CI、不交給背景 worker 自動執行，也不在 P0 提供真送出流程。
- **OpenSSL 邊界**：金鑰格式、解密與簽名只在 Signer Host 內發生；CLI／Host 的「不讀金鑰」以相依樹、符號／原始碼掃描、程序邊界與可選系統呼叫檢查證明。OpenSSL 缺失／版本不符／權限不正確／signer 鎖定／不可用一律 fail closed，不退回明文金鑰或環境變數。
- **不會默默建立 obligation**：任何新建 obligation 與 UserMetadata 的決定、PDA、tag/id、rent、指令次序都在 preview 明列並綁入確認 digest；未確認不簽名、不送出；失敗整筆交易原子回滾，不留半建立帳戶。

## 實作前待核實（非待決策）

1. **示例 obligation／reserve 原始帳戶資料**：目前只有公開 Portfolio snapshot，尚未抓取兩個 obligation／reserve 的原始 KLend 帳戶 bytes（slot、owner、market、deposit 狀態）；T1/T4 以公開 RPC 只讀抓取成 fixture（公開資料，不含私鑰）或合成 layout fixture 並註明。
2. **建立流程鏈上行為**：`initUserMetadata` 以 `user_lookup_table = Pubkey::default()`（不建 LUT）＋ `initObligation` tag=0/id=0/seed=default ＋ `refreshObligation`（空 remaining accounts）＋ `deposit...V2` 同一交易的實際模擬與大小；須以 fixture／vendor IDL 確認，未證前不簽。
3. **V2 optional farm placeholder**：`obligation_farm_user_state`／`reserve_farm_state` 缺席佔位符與 `farms_program` 帳戶序列化須以 vendor interface 與 IDL fixture 核實。
4. **OpenSSL 版本與 API 矩陣**：Signer Host 以 OpenSSL EVP（Rust `openssl` crate 或等價）解密 PKCS#8 加密 PEM／Ed25519 簽名；需在目標 macOS／Linux 的 OpenSSL 3.x／4.x 探測版本、`PEM_read_bio_PrivateKey`／`EVP_DigestSign` 等可用性（本機僅 OpenSSL 4.1.1 實測，作為 CLI 驗證參考）；不支援時 fail closed。
5. **Rent 與 SOL 餘額**：`getMinimumBalanceForRentExemption` 的實際 lamports（1032／3344 bytes）與 slot 時點，以及 SOL 不足、rent 變動時 preview bounds 與 fail-closed 行為需以 scripted RPC fixture 驗證。
6. **Signer Host 快取細節**：idle timeout 預設值（架構提案 5 分鐘，可設定）、`mlock`／OpenSSL secure memory 在目標平台成效、unlock client 經 Unix socket 傳遞 passphrase 的權限與測試（不落盤／不入 log）需 T1/T3 鎖定。
