# Kamino Agent Plugin

Rust 工作區依五層責任拆分為 19 個 crate，路徑採 `crates/<layer>/<crate>` 配置：`kernel`、`data`、`components`、`plugins`、`host`。`host` 提供兩個獨立執行檔：`kamino-agent`（CLI Host：唯讀查詢、KLend collateral 寫入流程與報告，不讀金鑰）與 `kamino-signer`（獨立 Signer Host：OpenSSL EVP 金鑰解密／簽名與記憶體快取解鎖）。CLI 啟動時會印出名稱與版本；唯讀查詢無需簽名或送交易。產品需求見 [plans/](plans/README.md)，簽名邊界與金鑰操作見 [docs/signing/](docs/signing/README.md)。

| 路徑 | 套件與用途 |
| --- | --- |
| [crates/kernel/form](crates/kernel/form) | `kamino-agent-kernel` 形式層：`machine!` 宣告式狀態機與 `data!` 邊界資料巨集，只檢查形式，沒有具體業務名詞或狀態集 |
| [crates/data/shared](crates/data/shared) | `kamino-agent-data` 資料層：跨邊界資料形狀、契約形狀、寫入意圖／簽名協議純資料與內嵌契約載入；使用 `data!` 宣告，不持有判斷方法 |
| [crates/components/task-contract](crates/components/task-contract) | `kamino-agent-component-task-contract` 元件層共用契約：僅抽象任務宣告、寫入授權與結果分類型別（不含執行期判斷輔助函式） |
| [crates/components/wallet-binding](crates/components/wallet-binding) | `kamino-agent-component-wallet-binding` 元件層：位址驗證、綁定決策與 host-facing binding 任務狀態機 |
| [crates/components/positions-query](crates/components/positions-query) | `kamino-agent-component-positions-query` 元件層：查詢任務狀態機、覆蓋率縮減、報告封存與 host-facing query 任務 |
| [crates/components/position-reconcile](crates/components/position-reconcile) | `kamino-agent-component-position-reconcile` 元件層：持倉歸屬、去重、衝突、欄位映射與核對任務狀態機 |
| [crates/components/write-transaction](crates/components/write-transaction) | `kamino-agent-component-write-transaction` 元件層：寫入意圖驗證、確認 digest 綁定、單次簽名／不重簽／終態的授權與執行狀態機 |
| [crates/plugins/portfolio](crates/plugins/portfolio) | `kamino-agent-plugin-portfolio` 插件層：portfolio 外部 I/O 邊界、純判斷與任務狀態機 |
| [crates/plugins/klend](crates/plugins/klend) | `kamino-agent-plugin-klend` 插件層：KLend 帳戶掃描、解碼、換算、collateral 發現／計劃與任務狀態機 |
| [crates/plugins/metrics](crates/plugins/metrics) | `kamino-agent-plugin-metrics` 插件層：metrics 補充查詢、來源品質判斷與任務狀態機 |
| [crates/plugins/rpc](crates/plugins/rpc) | `kamino-agent-plugin-rpc` 插件層：通用 JSON-RPC 交換、逾時／速率限制／錯誤分類與任務狀態機 |
| [crates/plugins/solana-tx](crates/plugins/solana-tx) | `kamino-agent-plugin-solana-tx` 插件層：canonical 交易編譯、v0／ALT 解壓縮、1,232-byte 界限、message digest 與簽名組裝驗簽 |
| [crates/plugins/tx-submit](crates/plugins/tx-submit) | `kamino-agent-plugin-tx-submit` 插件層：`getLatestBlockhash`／`simulateTransaction`／`sendTransaction`／status／rent／fee 呼叫與分類，只送凍結已簽 bytes |
| [crates/plugins/signer-client](crates/plugins/signer-client) | `kamino-agent-plugin-signer-client` 插件層：Unix sign socket 協議 client（`GetIdentity`／`SignMessage`）；不含金鑰、passphrase、OpenSSL 或 control protocol |
| [crates/plugins/openssl-signer](crates/plugins/openssl-signer) | `kamino-agent-plugin-openssl-signer` 插件層：OpenSSL EVP Ed25519 加密 PKCS#8 解密／簽名、key-file 權限與 zeroizing passphrase；只由 Signer Host 使用 |
| [crates/plugins/store](crates/plugins/store) | `kamino-agent-plugin-store` 插件層：本機設定唯讀查詢與跨行程鎖定條件寫入，不依賴 host 或其他插件 |
| [crates/plugins/terminal](crates/plugins/terminal) | `kamino-agent-plugin-terminal` 插件層：終端機輸入驗證與文字／JSON 報告、preview／write report 投影 |
| [crates/host/cli](crates/host/cli) | `kamino-agent-host` 主體層：表驅動 Host 行動者、唯一外部時鐘入口、獨占共用設定寫入授權、逆序資源生命週期、插件組裝 adapter，以及 `kamino-agent` 執行檔 |
| [crates/host/signer](crates/host/signer) | `kamino-agent-host-signer` 主體層：獨立 `kamino-signer` 執行檔（`serve`／`unlock`／`lock`／`status`）、sign／control socket、快取解鎖狀態機與審計；不依賴 CLI Host |
| [vendor/klend](vendor/klend) | KLend 原始碼快照，排除於工作區與建置之外。詳見[來源、BUSL-1.1 授權及核驗方式](vendor/README.md) |

元件層與插件層皆以一個能力一個 crate 拆分，crate 邊界與模組可見性由套件相依關係表達；插件不依賴 host 或其他插件，也不依賴任何元件實作 crate（僅可依賴共用宣告 crate `task-contract`）；元件只依賴 kernel、data 與 `task-contract`，不依賴或命名任何插件或 host。

## 契約邊界

元件與插件的對外契約只有其宣告的任務狀態機（`State`/`Event`/`SPEC`/`step`）、任務 session/handle 型別，以及其輸入、回答與結果分類型別；其餘 reader、decode、wire、http、json、fixed、layout、render、input 與純判斷輔助函式皆為 crate 內部實作，外部呼叫者只能透過任務機器使用。`compile_fail` doctest 驗證內部模組無法從 crate 外存取；batch 2 會進一步收緊內部可見性，並在各 crate 自己的 `tests/` 加入無外部依賴的原始碼掃描／allowlist 拒絕測試。

## 本機開發

使用支援 Rust 2024 edition 的穩定版工具鏈，含 rustfmt 和 Clippy。在根目錄執行以下命令。

```sh
cargo run --locked --bin kamino-agent -- --version
cargo run --locked --bin kamino-agent -- --help
cargo metadata --format-version 1 --no-deps --locked
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked --workspace --all-targets
```

CLI 指令為 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>`、`--config <id>`，以及端點覆寫旗標 `--rpc-url`、`--portfolio-url`、`--metrics-url`。Host wiring 測試位於 `crates/host/cli/tests/wiring.rs`，以腳本化任務機器替身驗證派發順序、傳值與生命週期；元件與插件規則分別在其所屬層各 crate 測試，黑箱驗收位於 `crates/host/cli/tests/acceptance.rs`。

### KLend collateral write commands（P0，離線驗收）

`deposit-collateral` 與 `withdraw-collateral` 只處理 KLend obligation 的抵押品注入／提取；唯讀命令的路由、設定與輸出完全不變。命令參數：

- `deposit-collateral --market <account> --reserve <account> --liquidity-base-units <u64> [--obligation <account>] [--wallet <address>] [--signer-socket <path>] [--confirm-digest <hex>] [--json]`
- `withdraw-collateral --market <account> --reserve <account> (--collateral-base-units <u64> | --all) [--obligation <account>] [--wallet <address>] [--signer-socket <path>] [--confirm-digest <hex>] [--json]`

`--wallet` 未提供時使用唯讀 binding store 的目前綁定（寫入流程絕不修改 binding）。Signer 只透過 Unix sign socket 的公開身分／簽名協議連線：可用 `--signer-socket` 或 `KAMINO_SIGNER_SOCKET` 設定；CLI 不接收金鑰路徑或 passphrase、不依賴 OpenSSL、不連 control socket，且不提供 `--obligation-id`、`--obligation-tag` 或 `--yes`。

#### 兩個公開範例 obligation 與市場

- 範例錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`：
  - 市場 `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`：obligation `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`，有一個 USDC deposit reserve `D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59` 及一個 cbBTC borrow reserve `37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK`。
  - 市場 `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`：obligation `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`，有一個 USDC deposit reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`，無 borrows。
- 無 obligation 範例錢包 `4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a`（市場 `7u3He…`）用於自動建立 Vanilla obligation 案例（合成公開 fixture 記錄預期 PDA／UserMetadata PDA）。公開範例錢包在每個 market 各只有一個 obligation，因此省略 `--obligation` 時會走既有 obligation 路徑，不建立新 obligation。

#### 既有 obligation vs 自動建立 Vanilla obligation

目標選擇（`plugins/klend`）：

- `--obligation` 指定時必須存在、owner 等於確認錢包、market 等於 `--market`；不存在回 `ObligationNotFound`，不會在指定地址建立新 obligation。
- 未指定 `--obligation` 時做完整 wallet-owned obligation 掃描（KLend program id + wallet owner + market filter，保留 context slot）：
  - 完整掃描且 context slot 有值、**0 個**：`deposit-collateral` 可規劃建立新 obligation；`withdraw-collateral` 永不建立，回 `ObligationNotFound`／`ObligationInitUnsupportedForWithdraw`。
  - **恰 1 個**：使用該既有 obligation（示例錢包兩個 market 各一，走此路徑）。
  - **多於 1 個**：`MultipleObligationsInMarket`，必須以 `--obligation` 指定，不按順序或金額猜選。
  - **掃描失敗／截斷／缺 context slot／任一帳戶解碼失敗**：`ObligationDiscoveryIncomplete`，絕不當成 0 而自動建立。
- P0 只支援 Vanilla `tag=0, id=0, seed1=seed2=default`；不提供指定其他 tag／id／seed。PDA：`obligation_pda = find_program_address([&[0u8], &[0u8], owner, market, default, default], KLEND_PROGRAM_ID)`；`user_metadata_pda = find_program_address([b"user_meta", owner], KLEND_PROGRAM_ID)`。PDA 已被佔用回 `ObligationPdaOccupied`。
- UserMetadata：若不存在，計劃先在同一交易建立 `initUserMetadata`（`user_lookup_table = default`，不建立 lookup table）；若存在但 owner／解碼／owner 欄位不符，回 `UserMetadataInvalid`。
- Rent：以 `getMinimumBalanceForRentExemption` 查詢 `UserMetadata` 1032 bytes（如需建立）與 `Obligation` 3344 bytes；查詢失敗回 `RentEstimateUnavailable`（不默認 0），SOL 不足回 `InsufficientRentBalance`。preview 顯示每項 rent、合計、slot、來源錢包與 SOL 餘額；rent 值綁入確認 digest 的 rent bounds。
- **同交易原子建立（CreateNew deposit）**，不拆成「先建立再存入」：
  1. `ComputeBudget`（1,000,000 CU）
  2. `initUserMetadata`（僅當 UserMetadata PDA 不存在；accounts：owner、fee_payer、user_metadata PDA writable、optional referrer placeholder、rent sysvar、system program；args `user_lookup_table=default`）
  3. `initObligation`（accounts：obligation_owner、fee_payer、obligation PDA writable、lending_market、seed1=default、seed2=default、owner_user_metadata、rent sysvar、system program；args `tag=0/id=0`）
  4. `refreshReserve`（目標 reserve）
  5. `refreshObligation`（新 obligation 空 remaining accounts）
  6. `depositReserveLiquidityAndObligationCollateralV2(liquidity_amount)`
  全部指令在同一交易；若 v0＋已驗證 ALT 仍超過 1,232 bytes，回 `TransactionTooLarge`，不拆交易、不簽部分交易。建立失敗時整筆交易原子回滾，不留只建立 UserMetadata 或 obligation 的半完成狀態。
- **既有 obligation 路徑**不含 `initUserMetadata`／`initObligation`：先 `refreshReserve` 所有 obligation 涉及 reserves 與目標 reserve，再 `refreshObligation`（deposit／borrow reserves 順序、referrer token states 若有、無 borrows 時仍依協議），最後主 V2 指令 `depositReserveLiquidityAndObligationCollateralV2` 或 `withdrawObligationCollateralAndRedeemReserveCollateralV2`（withdraw 若 destination ATA 不存在會先加 create-ATA；V2 optional farm accounts 使用 placeholder 與 `farms_program`）。`withdraw-collateral` 永不建立 obligation。

金額與 quote：

- deposit 輸入 SPL liquidity base units：`minted_collateral = floor(liquidity_amount × collateral_supply / total_liquidity)`，`actual_liquidity = ceil(minted_collateral × total_liquidity / collateral_supply) ≤ requested`；preview 顯示 requested、actual、minted、dust、decimals、bounds；拒絕 0、`u64::MAX`、溢位、超 deposit limit、source ATA 缺失或餘額不足（preflight；simulate 為準）。
- withdraw 輸入 collateral cToken base units 或 `--all`（解析為 obligation 對該 reserve 的 deposited amount）；`expected_liquidity = floor(collateral × total_liquidity / collateral_supply)`；preview 顯示 collateral、expected liquidity、decimals、bounds、projected LTV／health（若可算），全額提取且無 borrows 時警告 obligation 將被關閉並退回 rent。拒絕 0、`u64::MAX`、溢位、超出 deposited。

#### Preview、確認與報告

第一階段（或 TTY 文字模式）讀取公開 signer identity、KLend 帳戶掃描與 reserve quote，投影 preview 並顯示 exact confirmation digest；preview 明示 existing 或 will-create（PDA、`tag=0`／`id=0`、是否建立 UserMetadata、rent 明細與總額）、reserve、mint／decimals、精確 base-unit 與十進位數量、quote bounds、fee bound、SOL 餘額、指令摘要與 warnings。確認 digest 綁定不可變意圖、目標、obligation action、PDA／tag/id、`create_user_metadata`、金額、bounds、rent bounds、signer 公鑰與政策版本；任何 existing↔create、金額、quote、rent 或 signer 變動都會使舊 digest 不匹配。

- 非 TTY／`--json` 為兩階段：第一階段只輸出 preview report（`status=preview`），第二階段帶 `--confirm-digest <hex>` 重建相同意圖並比對 digest。TTY 文字模式須輸入完整 digest 才繼續；拒絕空白／錯誤 digest，無 `--yes`。確認有 TTL，過期回 `ConfirmationExpired`。
- 確認後先以 fresh blockhash 編譯 v0 message（檢查 1,232-byte 限制），呼叫 `simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`，commitment 明確）；模擬通過才透過 signer sign socket 簽一次，本地驗簽且公鑰等於確認錢包，簽名後凍結 signed bytes。
- 簽名後只重送同一份 signed bytes、先查 `getSignatureStatuses`，不重簽、不重建；duplicate／already processed 視為同一 signature 已受理；不明結果為 `unknown`／`not_confirmed`，blockhash 過期且未見鏈上紀錄為 `NotConfirmed`。報告為 `tx-output/v1`（`schemaVersion=tx-output/v1`），文字與 JSON 同義，含 `obligationAction`、`createdObligation`、`createdUserMetadata`、rent、signature、slot、固定錯誤碼與 next action。

#### V2 與 fail-closed 條件

- P0 只建 V2 綜合指令（deposit/withdraw），V1 只作對照／向量，不簽 V1；未知程式、額外指令、KTX opaque base64 一律拒絕，不簽 opaque。
- Fail closed（固定錯誤碼、不簽名、不送出）：obligation 建立失敗（`ObligationPdaOccupied`、`UserMetadataInvalid`、`InsufficientRentBalance`、`SimulationFailed`／`TransactionTooLarge`）；deposit `DepositLimitExceeded`、`DepositDisabledOutsideElevationGroup`、`SameElevationGroupMismatch`、`MaxReservesAsCollateral`、`WorseLtvBlocked`、`NetValueRemainingTooSmall`；withdraw health／LTV 錯誤（協議 `WithdrawTooLarge`／`WithdrawTooSmall`／`MaximumWithdrawValueZero` 等映射為 `WithdrawWouldViolateHealth`，另有 `LiabilitiesBiggerThanAssets`／`WorseLtvThanUnhealthyLtv`、`ObligationCollateralEmpty`、`ObligationInObsoleteReserve`）；reserve 流動性不足 `InsufficientLiquidity`、需要提款佇列 `WithdrawQueueRequired`、提款上限 `WithdrawalCapReached`；collateral 在 farm `CollateralStakedInFarm`；reserve／obligation stale、`ReserveObsolete`、`ReserveVersionMismatch`、`ReserveEmergencyMode`、`ObligationStale`；source／destination token account 缺失；rent 查詢失敗；quote 超出 bounds `BoundsExceeded`；模擬失敗或 log 錯誤；signer `SignerUnavailable`／`SignerLocked`／`SignerProviderUnsupported`／`HardwareSignerUnavailable`／`SignerIdentityMismatch`／`SignerDenied`；blockhash 過期（簽名前可於 bounds 內重建重模擬，簽名後不得送出或重簽，回 `ExpiredBeforeBroadcast`）。obligation 全額提取且無 borrows 時報告記錄 `ObligationClosed` warning／rent 變更，不默默關閉。

#### Signer Host 快取解鎖生命週期與安全限制

P0 的 Signer 形態是獨立本地 `kamino-signer` 行程＋Unix socket，CLI 不讀金鑰、不連 control socket。簡要生命週期（完整文件見 [docs/signing/signer-host.md](docs/signing/signer-host.md)）：

- `kamino-signer serve --socket <sign.sock> --control-socket <control.sock> --key <enc.pem> --public-key <base58> [--idle-timeout 300]` 啟動為 `Locked`，不讀 passphrase、不解密；`GetIdentity` 可回公開 identity／provider／state，`SignMessage` 回 `SignerLocked`。
- `kamino-signer unlock --control-socket <control.sock> [--passphrase-fd <n>]` 從 `/dev/tty`（關閉 echo）或繼承數字 fd 讀 passphrase，經 control socket 送一次 `Unlock`；兩端立即 zeroize。不接受 passphrase 字串 argv、env 或檔案。`kamino-signer lock` 明確鎖定；`kamino-signer status` 查詢 `locked`／`unlocked`。
- 解鎖成功驗證解密公鑰等於 `--public-key` 才快取 `EVP_PKEY`；`Unlocked` 時只有成功簽名會重置 idle deadline（預設 idle timeout 300 秒，允許 1–86400 秒）。explicit lock／idle timeout／SIGTERM／SIGINT／金鑰檔變更（inode／mtime／size 等快照改變）都會 drop `EVP_PKEY`、清除快取並回 `Locked`。
- 解鎖失敗累計次數（預設 5 次）後進入冷卻（預設 30 秒，`TooManyUnlockAttempts`），期間不做解密；OpenSSL 失敗只回固定碼，不回顯 stderr。
- socket 都位於 0700 目錄、socket 檔 0600、accept 時檢查 peer UID；sign socket 只收 `GetIdentity`／`SignMessage`，control socket 只收 `Unlock`／`Lock`／`Status`；protocol `provider` 欄位含 `openssl | hardware`，`hardware` 只保留 enum 與錯誤碼，P0 fail closed 不實作。
- 安全限制：金鑰檔必須 regular file（非 symlink）、owner／0600、絕對路徑，父目錄 0700；Signer Host 啟動設 `RLIMIT_CORE=0`，passphrase 嘗試 `mlock`（盡力）並 zeroize。`Unlocked` 期間 `EVP_PKEY` 在 Signer Host 記憶體，同 UID 惡意程式若可 ptrace／讀取行程記憶體仍有窗口風險；swap／休眠／備份與同 UID control socket 存取無法完全阻止，若需更強隔離請以獨立 OS 使用者執行 Signer Host；P0 不使用 OS keychain、不支援硬體錢包。詳細操作、format 與限制見 [docs/signing/](docs/signing/README.md)。

P0 不提供真主網送出流程或測試：預設測試全程離線，使用 fake signer server（執行時動態產生測試金鑰）、scripted RPC／時間／sleeper 與合成公開 fixtures（`fixtures/klend/collateral/`）；不讀真金鑰、不連網、不碰 keychain。相關驗收位於 `crates/host/cli/tests/write_acceptance.rs`、`write_wiring.rs`、`write_boundaries.rs`、`signer_boundary_audit.rs` 與 `crates/plugins/terminal/tests/write_projection.rs`；CLI 不讀金鑰的相依樹／binary 符號／原始碼／repo 秘密掃描由 `write_boundaries.rs` 與 `signer_boundary_audit.rs` 在預設測試中斷言。

### 真實外部來源與端點參數

`RealTaskRunner::live` 以 `ureq`（含 rustls TLS）注入三類外部讀取埠，全部唯讀；只支援 `mainnet-beta`，`devnet` 與 `testnet` 一律回報 `UnsupportedNetwork`，在送出任何 HTTP 或 RPC 請求前終止（零請求），也不會默換主網。預設端點或明示覆寫端點連線失敗、逾時、429、截斷或壞回應仍按規則成為部分或失敗缺口，不改用其他端點。

端點的覆寫優先序三者一致：**CLI flag > 環境變數 > 內建預設**。空白（或只有空白字元）的 flag／環境變數不覆寫成空端點，會落到下一個優先序或內建預設。`--portfolio-url` 與 `--metrics-url` 只覆寫 base URL，實際 path 與 query 由插件附加。

| 來源 | CLI flag | 環境變數 | 內建預設 | 端點與行為 |
| --- | --- | --- | --- | --- |
| RPC／KLend 帳戶掃描 | `--rpc-url <mainnet-rpc-url>` | `KAMINO_RPC_URL` | RPC URL `https://api.mainnet-beta.solana.com` | JSON-RPC POST、有界逾時；掃描 KLend 帳戶與 reserve。重試與指數退避由 Host 在任務狀態表外排程；連線失敗、逾時、429、截斷仍為缺口，不改用其他端點。 |
| Portfolio API | `--portfolio-url <mainnet-portfolio-api-url>` | `KAMINO_PORTFOLIO_URL` | base URL `https://api.kamino.finance` | 單一 `GET /portfolio/{wallet}`，一次回應全部 8 個 sections（`lending`、`multiply`、`leverage`、`earn`、`privateCredit`、`liquidity`、`staking`、`withdrawTickets`）；無分頁、無 cursor。HTTP 失敗、404、429、壞 JSON、section errors 與 stream-held 均保留為部分或失敗缺口，不會變成空集合。 |
| Metrics API | `--metrics-url <mainnet-metrics-api-url>` | `KAMINO_METRICS_URL` | base URL `https://api.kamino.finance` | 依 source-map／field catalog 以五個真實端點補讀 metrics（見下）；保留 truncatedHistory、pending、not-applicable、null／缺值與未知期間，不捏造數字或默認期間。 |

Metrics 五個真實端點（全部為 `GET`，base 為 `https://api.kamino.finance` 或 `--metrics-url`／`KAMINO_METRICS_URL` 覆寫的 base）：

- obligation PnL：`/v2/kamino-market/{market}/obligations/{obligation}/pnl`
- vault PnL：`/kvaults/users/{wallet}/vaults/{vault}/pnl`
- vault metrics：`/kvaults/vaults/{vault}/metrics`
- liquidity user PnL：`/v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`
- strategy metrics：`/strategies/{strategy}/metrics?env=mainnet-beta`

三個端點可各自覆寫，逾時採同一有界設定（`HostConfig::with_rpc_timeout`）。Portfolio 與 metrics 插件各自宣告注入的 HTTP 埠，不互相依賴，也不依賴 host 型別。`RealTaskRunner::offline` 仍提供明確失敗的離線來源，供既有離線測試使用。

### 欄位目錄、契約 fixture 與離線測試

- 欄位目錄的 page_version 為 `portfolio-positions@2026-12-18.1`（`contracts/positions/versions.json`；reference date `2026-12-18`），JSON schema 為 `cli-output/v1`。
- 2026-12-18 實測 API 回應的原始 JSON shape 錄製於 `fixtures/positions/contracts/`：Portfolio 單一錢包回應與 Metrics 五個端點回應，並由 `manifest.json` 記錄來源 URL、endpoint、HTTP status、擷取時間（UTC）與公開地址／去識別說明；不儲存任何密鑰、簽名或認證 headers。
- 離線測試政策：`cargo test --locked --workspace --all-targets` 全程離線，以固定 `HttpTransport` replay 上述 fixture 與故障注入（HTTP 404/429/500／逾時、壞 shape、缺值、section errors），不連網、不使用真實憑證；CI 不執行網路測試。
- Opt-in 主網 smoke：`crates/host/cli/tests/mainnet_smoke.rs` 內兩個測試皆為 `#[ignore]`，不屬預設 `cargo test` 或 CI；需要網路時手動設定 `KAMINO_RUN_MAINNET_SMOKE=1` 才執行，未設定時只印跳過訊息。兩者分開：一個是既有唯讀查詢 smoke，一個是 KLend collateral 未簽交易 **模擬** smoke。
  - 既有唯讀查詢 smoke（`mainnet_smoke_query_returns_parsed_report_without_stub_failures`）：

    ```sh
    KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked -p kamino-agent-host --test mainnet_smoke mainnet_smoke_query_returns_parsed_report_without_stub_failures -- --ignored --nocapture
    ```

    可用 `KAMINO_SMOKE_WALLET` 覆寫公開錢包；測試使用暫存設定目錄、只讀、不簽名、不送交易、不需 keychain 憑證，只斷言報告可解析且無舊 URL／404／認證失敗，不設市場數值或延遲 parity 門檻。
  - KLend collateral 模擬 smoke（`mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing`）：

    ```sh
    KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked -p kamino-agent-host --test mainnet_smoke mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing -- --ignored --nocapture
    ```

    只透過公開 `RealTaskRunner`／`HostTasks` 讀取公開 mainnet 帳戶、建立 canonical `TransactionPlan` 與未簽 v0 message，再呼叫 `simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`）；**不讀金鑰、不連 signer、不簽名、不送出**（測試內建的 recording transport 斷言只出現讀取／模擬方法，絕不出現 `sendTransaction` 或 `getSignatureStatuses`）。公開參數可用環境變數覆寫：`KAMINO_SMOKE_WALLET`（預設 `Cv4Yf4…9zo9r`）、`KAMINO_SMOKE_MARKET`（預設 `7u3He…5PfF`）、`KAMINO_SMOKE_OBLIGATION`（預設 `FWNcAv…qFNh`）、`KAMINO_SMOKE_RESERVE`（預設 `D6q6…gJ59`）、`KAMINO_SMOKE_OPERATION=deposit|withdraw`（預設 `deposit`；withdraw 需 `KAMINO_SMOKE_COLLATERAL_BASE_UNITS` 或 `KAMINO_SMOKE_ALL=1`）、deposit 金額 `KAMINO_SMOKE_LIQUIDITY_BASE_UNITS`（預設 `1000000`），以及 `KAMINO_RPC_URL` 覆寫公開 mainnet RPC 端點。若真實鏈上狀態觸發 fail-closed（例如 reserve stale、farm collateral、PDA／layout 驗證不符或 quote 條件不滿足），smoke 會印出 `observation: stage=… refused=<固定錯誤碼>` 後正常結束，不簽名不送出；成功到達模擬時則印出 message 長度、digest、指令摘要、`SimulationOutcome` 與 RPC 方法清單。結果只作人工觀察，不作發布門檻，不設價格／延遲 parity 門檻。
- 預設 `cargo test --locked --workspace --all-targets` 不執行任何 `#[ignore]` 網路測試、不讀真金鑰、不連網、不碰 OS keychain；CI 亦不執行主網 smoke。
