# Kamino Agent Plugin｜KLend Obligation 抵押品注入與提取（需求草案）

## 問題與目的

現有 CLI（`bind`、`view`、`unbind`、`query`）是唯讀的錢包地址綁定與持倉查詢工具；原 `plans/20261217T1514Z-wallet-positions` 明定不含交易建立及發送。董事長澄清本次主要目的是：

> 支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」——即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn vault withdraw、Farms stake 或 Liquidity。

「stake」按董事長澄清理解為**抵押品注入（collateral deposit）**，不是 Kamino Farms 的質押。本計劃只做架構設計，**本輪不實作交易功能、不改 main、不改版本號**；stage 保持 `draft`，未經董事長批准不開始實作。

董事長另有兩項方向，本計劃保留並納入：

1. **OpenSSL 加密私鑰儲存**：私鑰以 OpenSSL 支援的加密格式保存，評估安全解密、Ed25519 簽名、passphrase 提供方式與零化。
2. **CLI 不讀取金鑰就送交易**：「CLI 不讀金鑰」必須是可測試、可證明的邊界：CLI／Host 只建立未簽交易，把待簽訊息交給獨立 signer 流程，取回簽名後再送出；金鑰只在獨立 Signer Host／OpenSSL 子程序短暫存在。

本計劃 requirement owner 是產品規劃司司長、architecture owner 是架構設計司司長、implementation owner 是軟件開發司司長。既有唯讀計劃的 R1–R8、P 與輸出契約保持不變。

## 使用者與情境（提案）

以下使用提案；目標錢包與 obligation 是操作對象，不硬編碼任何錢包或市場。目前測試錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r` 有兩個 obligation：`FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`（market `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`）與 `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`（market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`）；計劃須支援任何已綁定錢包及其既有 obligation，測試須覆蓋這兩個市場範例。

1. **抵押品注入（deposit collateral）**：使用者提供既有 wallet-owned obligation、market、reserve 與要存入的 SPL token 數量（base units）。CLI 先讀 obligation／reserve／token accounts 並顯示錢包、網路、market、obligation、reserve、mint／decimals、要求存入的 token 數量、實際會存入的 token 數量與預估鑄造的 collateral cToken 精確數量、費用／租金、必要 refresh／ATA 指令與任何風險；經明確二次確認後，先模擬，成功才把未簽訊息交給 signer，取回簽名後送出並回報簽名／slot／結果。若沒有既有 obligation，不自動建立。
2. **抵押品提取（withdraw collateral）**：使用者提供既有 wallet-owned obligation、market、reserve 與要提取的 collateral cToken 數量（或全部）。CLI 顯示 collateral 數量（base units／cToken decimals）與預估收到的 underlying token 數量（floor 及 bounds）、提取後預估 LTV／健康狀況、market／obligation／reserve／mint、費用與租金；經二次確認、模擬成功才簽名送出。若提取會令 borrow health／LTV 不合格、reserve 可用流動性不足、有 withdraw queue／cap 限制、collateral 目前 staked 在 farm 而未能直接提取，一律 fail closed，報清楚原因且不簽名。
3. **失敗與拒絕**：未綁／未提供 signer、signer 公鑰與確認錢包不符、obligation 不屬於錢包或 market 不符、reserve 不屬於 market、obligation 不存在、reserve 處於 emergency／obsolete／版本不符、金額為零或溢位、模擬失敗、signer 拒絕、送出結果不明等，都有固定原因與下一步；不簽名、不送出，不改 binding。
4. **唯讀命令不變**：`bind`、`view`、`unbind`、`query` 的行為、輸出與零簽名／零發送保證完全保留。

## 範圍

### P0（首版只做這兩個 KLend lending 抵押品操作）

| 操作 | 目標 | 協議指令（vendor/klend 核實） | 說明 |
|---|---|---|---|
| **抵押品注入** | 既有 wallet-owned KLend obligation（`--market` + `--obligation`）、指定 reserve（`--reserve`）、SPL token base units | `depositReserveLiquidityAndObligationCollateralV2(liquidity_amount: u64)`（V2 為官方 SDK 預設；V1 為相容舊路徑，兩者差異見 architecture §2）；前置 `refreshReserve`（obligation 涉及的全部 deposit／borrow reserves 與目標 reserve）及 `refreshObligation`；`ComputeBudget` 指令；來源 SPL token 帳戶須已存在（不自動建立空帳戶） | 把錢包 SPL token 存入 reserve 並把鑄得的 collateral 記入指定 obligation 的 collateral。只支援已存在且屬於確認錢包的 obligation；**不自動 `initObligation`**。金額輸入為 SPL liquidity base units；preview 同時顯示 requested、protocol 實際存入（≤ requested）及精確 minted collateral。 |
| **抵押品提取** | 同上既有 obligation、reserve；輸入 collateral cToken base units 或全部（`--all`） | `withdrawObligationCollateralAndRedeemReserveCollateralV2(collateral_amount: u64)`；前置與 deposit 相同的 refresh 指令；必要時建立目的地 liquidity token ATA（租金明示）；`ComputeBudget` | 從 obligation 移除 collateral、贖回 reserve liquidity 到錢包 ATA。金額語義以 **collateral cToken base units** 為 protocol 原語；preview 同時顯示 collateral 與預估收到的 liquidity（floor 及 bounds）。提取前必須通過 owner／market／obligation／reserve 驗證與模擬；健康檢查、LTV、可用流動性、withdrawal queue／cap、collateral farm 等失敗即 fail closed。全部提取且無 borrows 時，KLend 會關閉 obligation 並退租金；preview 明示此結果。 |

**P0 明確不做**：`initObligation`（是否支援列待董事長決定／P1；不默默建立）；borrow、repay、leverage、Multiply、loop、swap；KLend 提款佇列的 enqueue／cancel／withdraw queued；obligation collateral 的 farm 質押／unstake（偵測到即 fail closed）；reward harvest／claim；KTX 直接簽名；批次交易；任意 instruction builder。

### 已由 P0 移出（依董事長澄清）

- **Earn Vault（KVault）withdraw**：不是本次主要目的，由 P0 移出；可列未來 P1／不支援。
- **Farms stake／unstake／withdraw-unstaked**：董事長澄清的「stake」是抵押品注入，不是 Farms staking；全部由 P0 移出。
- **Liquidity strategy withdraw-all**：由 P0 移出，列未來 P1／不支援。
- **KLend reserve 單純 cToken redemption（無 obligation）**：由 P0 移出；P0 只透過 obligation collateral withdraw 贖回。可列未來 P1／不支援。
- Deposit（普通存入 reserve 不進 obligation）、borrow、repay、Multiply、Omni、private credit、swap／limit order、KMNO 治理質押、reward harvest、delegated farm stake、提款佇列入隊、部分 Liquidity withdraw、非 mainnet-beta 寫入、硬體錢包實作（只預留接口評估）。

**重要限制**：任何鏈上確認的交易不可撤回。KLend collateral 是借貸抵押品；提取會降低 collateral 與 LTV 空間；注入會增加抵押品但可能受 obligation 的 elevation group／max reserves as collateral／LTV 規則限制。Farm 質押的 collateral 不能直接以此 P0 路徑提取，必須 fail closed；提款佇列／cap 限制不做自動入隊或繞過。

## 優先次序

| 次序 | 使用者可以完成的事 | 驗收 |
|---|---|---|
| 1 | 在不讀取私鑰的前提下，預覽並明確確認 KLend obligation 的抵押品注入或提取 | R1–R6 |
| 2 | 先模擬，健康／流動性／queue／cap／farm 不合格即 fail closed；簽名後安全送出與確認 | R7–R9 |
| 3 | 全部預設測試離線，金鑰與 passphrase 不落地、不入庫；主網只 opt-in 模擬 | R10–R12 |

## 驗收條件

以下 R1–R12 為本計劃自成一組的候選驗收，不是 `20261217T1514Z-wallet-positions` 的 R1–R8；既有唯讀 R1–R8 仍須保持通過。

| 編號 | 前提與操作 | 判定方式 |
|---|---|---|
| R1 | 既有 bind／view／unbind／query；呼叫範圍外操作（Earn withdraw、Farms stake、Liquidity withdraw、initObligation、borrow/repay、非 mainnet-beta） | 唯讀命令的輸出、JSON、規則與零簽名／零發送不變。範圍外操作在讀取 signer、模擬、簽名、送出前以固定錯誤拒絕，零網路寫入請求。 |
| R2 | 以 fake signer 與假金鑰目錄執行寫入命令；嘗試把私鑰、passphrase、keystore 路徑內容放進 CLI 參數、環境變數、binding store、設定或輸出 | CLI／Host binary 的相依樹與原始碼不含 OpenSSL 金鑰解析或私鑰型別；send 流程不接受私鑰、passphrase 或加密錢包路徑，只接受 signer 連線位置。binding 設定、JSON、文字、日誌、錯誤與行程列表均無私鑰或 passphrase。測試金鑰與 passphrase 只在執行時於暫存目錄產生，絕不進版本庫或 fixture。 |
| R3 | 對 deposit／withdraw 生成 preview，顯示錢包、網路、market、obligation、reserve、mint／decimals、精確數量與單位、預估 collateral／liquidity、費用與租金、refresh／ATA 指令、健康／風險警告；之後分別改錢包、market、obligation、reserve、mint、金額、收款人、signer、加未知 instruction、過期或取消確認 | preview 欄位齊全；未知估值不顯示為 0。確認綁定不可變意圖、目標、金額、bounds、signer 公鑰與政策版本；任何實質變動使確認失效並要求重新確認。取消、無 TTY 且未提供正確確認 digest、過期確認均不簽名、不送出。文字與 JSON 語意一致。 |
| R4 | 測試 deposit／withdraw 的 0、1、u64 最大、超過餘額／obligation deposited、缺小數、不同 decimals、最大可提取、rounding 邊界 | deposit 輸入為 SPL liquidity base units：protocol 以 `collateral = floor(requested × supply / total_liquidity)` 鑄造，實際存入 `actual_liquidity = ceil(collateral × total_liquidity / supply) ≤ requested`；preview 同時顯示 requested、actual（≤ requested）與 exact minted collateral（cToken base units／decimals），殘差留在錢包，無浮點數。withdraw 輸入為 collateral cToken base units（`--all` 取目前 obligation deposited amount）：protocol 以 `liquidity = floor(collateral × total_liquidity / supply)` 贖回；preview 顯示 collateral 與 expected liquidity（floor）及 bounds。零、溢位、超出餘額、超出 deposited、u64::MAX 魔數皆拒絕。 |
| R5 | 以現有兩個 obligation 範例及任意已綁定錢包測試：obligation 不存在、owner 不同、obligation.market 不同、reserve.market 不同、market／reserve 程式 owner 錯、reserve obsolete／emergency／version 不符、obligation 已滿 deposits 數、錢包 token account 不存在 | 只接受既有且 `obligation.owner == 確認錢包`、`obligation.lending_market == --market`、`reserve.lending_market == --market`、accounts 由 KLend program 擁有的目標。無 obligation 時回 `ObligationNotFound`，絕不自動 `initObligation`；其餘固定錯誤且零簽名、零送出、零餘額變動。支援任意已綁定錢包，不硬編碼錢包或市場。 |
| R6 | 對每個操作以固定帳戶資料建立 canonical `TransactionPlan`，拆解並逐一核對指令與帳戶 | 使用 V2 綜合指令（deposit V2／withdraw V2）；核對 program id（KLend）、instruction discriminator、args（`liquidity_amount` 或 `collateral_amount`）、帳戶順序與 signer／writable 旗標、PDA（lending market authority、reserve liquidity/collateral mint 與 supply vault、user metadata？不需要；referrer token state 如適用）、obligation 與 reserve 關聯、refresh_reserve 所有涉及 reserves、refresh_obligation remaining accounts（deposit reserves、borrow reserves、referrer token state）、compute budget、ATA 建立（如需要）、V2 optional farm account 佔位符與 farms program。拒絕未知程式、額外指令、錯誤 mint／owner、缺失帳戶。交易大小不超過 Solana 1,232 bytes（v0＋ALT）；序列化／反序列化有固定向量。KTX 回傳 opaque base64 不得直接簽名；KTX OpenAPI klend deposit/withdraw 缺少 obligation 參數，P0 不以 KTX 建構指定 obligation 交易，只保留解碼驗證 adapter 評估。 |
| R7 | 以 scripted RPC 模擬 deposit／withdraw，涵蓋成功、deposit limit／LTV 變差、health／LTV 超限、withdraw 超額、reserve 可用流動性不足、withdraw queue 或 withdrawal cap、collateral staked 在 farm、reserve stale／emergency／version、價格不可得、blockhash 過期、quote 超出 bounds | 簽名前必定模擬；所有以下情況 fail closed、固定原因、不簽名、不送出：borrow health／LTV 不合格或模擬回 `WithdrawTooLarge`／`WithdrawTooSmall`／`MaximumWithdrawValueZero`／`NetValueRemainingTooSmall`／`LiabilitiesBiggerThanAssets`／`WorseLtvThanUnhealthyLtv`；reserve `freely_available_liquidity_amount` 不足以支付預計 liquidity 或排隊中的 `queued_collateral` 使可用額不足（`InsufficientLiquidity`）；withdrawal cap 已滿（`WithdrawalCapReached`）；collateral 目前 staked 在 farm（`reserve.farm_collateral != default` 或 obligation farm user state 有 active stake）；reserve／obligation stale 或價格狀態不合格；simulation err／log error。不自動入隊、不自動 unstake farm、不自動 init obligation。超過 preview bounds 需重新確認。 |
| R8 | 以 fake signer 與隔離 signer 測試程式檢查簽名呼叫 | signer 只收到待簽完整訊息 bytes（及必要版本／digest），只回 Ed25519 簽名與 signer 公鑰；Host 驗簽、確認公鑰等於確認錢包。每次簽名請求只簽一次；digest 不符、簽名驗證失敗、signer 公鑰不符、拒絕或不可用均不送出。簽名以前 blockhash 過期可在同一確認 bounds 內重建重模擬；簽名後、送出前過期不得送出或重簽，報 `ExpiredBeforeBroadcast`，新嘗試需新確認。 |
| R9 | 送出後模擬 accepted／duplicate／already processed、processed／confirmed／finalized、timeout、429、connection reset、dropped、blockhash expired、RPC 不明 | 簽名後 signed bytes 凍結；重試只重送同一份已簽 bytes，並先查 `getSignatureStatuses`；不得重簽或重建後自動重送。鏈上確認才標 confirmed；逾時／不明／expired 且未證實失敗報 `unknown`／`not_confirmed`，提供 signature 與下一步；成功時報告 slot；新的嘗試需新確認。 |
| R10 | 全部預設測試與 CI；另檢查 opt-in 主網流程 | 預設測試全程離線，所有 RPC、帳戶資料、交易、時間、signer 以 scripted double／fake／可注入時鐘提供；無真網路、真金私鑰、真實 passphrase、OS keychain 存取。測試金鑰與 passphrase 只可在測試執行時於私有暫存目錄動態產生，測試後刪除；絕不進版本庫或 fixture。主網只允許手動 opt-in、`#[ignore]` 的 **模擬**（不簽名、不送出）；真實寫入是手動操作，不屬 CI 或發布門檻。 |
| R11 | 五層依賴與狀態機窮舉測試；既有唯讀測試與 binding store 測試 | 元件不命名插件；插件互不依賴，只讀 data／task-contract；Host 只透過任務狀態機傳值與啟動，不直接呼叫純函數；計時、重試、退避在 Host 狀態機外；沒有寫入 journal 或第二份設定真相。binding store 完全不改；所有唯讀測試與 contract 保持通過。 |
| R12 | 每個終態與失敗路徑輸出文字及 JSON；檢查欄位與退出碼 | `WriteReport` 包含 schema version、命令、操作、錢包、網路、market／obligation／reserve、資金 mint／decimals、精確 collateral／liquidity 數量與單位、signature（若已簽）、status、slot／時間、fee／rent、warnings、fixed error code 與 next action；文字與 JSON 同義。任何路徑不回顯私鑰、passphrase 或敏感輸入；失敗不 panic；未證實不宣稱完成。 |

## 限制與驗證

- **本輪只交付架構文件**：本 PR 不含可執行交易功能、不改 main、不改版本號。R1–R12 是未來實作與驗收依據。
- **不把主網寫入當預設測試**：真實鏈上狀態、RPC 延遲與價格波動只作上線後觀察；預設驗收使用固定／錄製帳戶資料、交易雜湊向量與手動 opt-in 模擬。任何真實主網寫入須由使用者手動提供 signer 並明確確認，不進 CI、不交給背景 worker 自動執行。
- **OpenSSL 邊界**：金鑰格式、解密與簽名只在使用者控制的 Signer Host 內發生；CLI／Host 的「不讀金鑰」以相依樹、符號／原始碼掃描、程序邊界與可選系統呼叫檢查證明。OpenSSL 缺失／版本不符／權限不正確／signer 不可用一律 fail closed，不退回明文金鑰或環境變數。
- **未決策不代定**：signer 部署形態、passphrase 政策、硬體錢包預留、是否支援 initObligation、提款輸入單位語義，列於下方待董事長決定，本文件不替董事長選擇。

## 待董事長決定的選項

1. **Signer 邊界形態**：
   - 選項 A（建議）：CLI／Host 只連獨立本地 Signer Host process（Unix domain socket）；Signer Host 擁有 OpenSSL 金鑰與 passphrase 流程；CLI binary 不連結 OpenSSL／金鑰解析。程序隔離與可測試性最強，需管理 signer 啟動與 socket 權限。
   - 選項 B：in-process signer 插件（同一 CLI 行程）。使用較方便，但私鑰在同一行程記憶體，無法從 OS 層證明 CLI 行程未接觸金鑰。
   - 選項 C：每次由 CLI 啟動 `openssl` 子程序簽名。私鑰只在子程序解密，但 CLI 必須持有金鑰路徑並可能處理 passphrase，行程列舉與暫存／繼承 fd 風險較高，較難證明 CLI 不接觸金鑰。
2. **Passphrase 提供與解鎖政策**：
   - 選項 A（建議）：每次簽名前由 Signer Host 直接從 TTY／專用 fd／askpass 要求輸入 passphrase，不經 CLI、不落盤、不快取；最安全，但每次交易要人工輸入，非互動環境不可用。
   - 選項 B：Signer Host agent 解鎖一次後在記憶體快取 passphrase 或已解鎖金鑰，具 idle timeout／lock／停止時零化；方便連續操作，但記憶體暴露時間延長，需額外鎖定與審計。
   - 選項 C：使用外部憑證／硬體錢包（如 Ledger／Trezor）或系統級 secret service 作簽名器；超出本次 OpenSSL 金鑰庫範圍，需另設 provider。
3. **硬體錢包**：是否自 P0 起即保留同一 signer protocol 的 provider 欄位與錯誤碼（只設計不實作，建議），或完全延後至未來版本。
4. **`initObligation`**：P0 只支援既有錢包 obligation，不自動建立；是否把 `initObligation` 放 P1（需 `owner_user_metadata` PDA、tag／id／seed 檢查、租金與 PDA 推導、只建立空 obligation），或永久不在本工具範圍？建議 P0 不做，P1 另案評估，避免在使用者不知情時建立新帳戶。
5. **提款金額輸入語義**：
   - 選項 A（建議）：protocol-native 的 **collateral cToken base units**（另有 `--all` 取目前 obligation deposited amount）；preview 同時顯示預估收到的 underlying liquidity（floor）與 bounds。無轉換歧義，與 handler 及 SDK 的 `getWithdrawCollateralAmount` 原語一致。
   - 選項 B：允許以 **underlying liquidity token base units** 指定提款，轉成 collateral cToken 數量（需定義最小 collateral／捨入方向與 bounds；preview 仍顯示兩者）。對使用者較直觀，但演算法需要明確 owner 裁決。
6. **主網真實寫入門檻**：本計劃建議預設只允許手動 opt-in 主網模擬（不簽名、不送出）；是否在 P0 後段允許使用者手動小額真主網驗證（非 CI、非發布門檻），由董事長決定。

## 待補證據（實作前／T1 核實）

- 現有兩個 obligation 與相關 reserve 的實際 on-chain 帳戶資料（可用公開 RPC 只讀抓取成 fixture；含 slot、owner、market；不含私鑰）；目前只有 Portfolio API 快照，尚未抓取原始 KLend 帳戶 bytes。
- V2 instruction 的 optional farm account 佔位符序列化與 farms program 帳戶；須以 vendor/klend-interface 與 IDL fixture 核實。
- KTX `/ktx/klend/deposit`／`withdraw` 沒有 obligation 參數，是否可用於指定 obligation 須再查官方 API；未證前只作解碼驗證 adapter 評估，不用於簽名。
- OpenSSL 版本矩陣（AES-256-CBC＋PBKDF2-HMAC-SHA256 或 scrypt、Ed25519 `pkeyutl -sign -rawin`）在目標 macOS／Linux 部署環境的可用性；目前只在 macOS OpenSSL 4.1.1 實測。
