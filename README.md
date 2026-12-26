# Kamino Agent Plugin

Rust 工作區依五層責任拆分為 20 個 crate，路徑採 `crates/<layer>/<crate>` 配置：`kernel`、`data`、`components`、`plugins`、`host`。`host` 提供兩個獨立執行檔：`kamino-agent`（CLI Host：唯讀查詢、KLend 四項持倉管理操作與報告，不讀金鑰）與 `kamino-signer`（獨立 Signer Host：OpenSSL EVP 金鑰解密／簽名與記憶體快取解鎖）。CLI 啟動時會印出名稱與版本；唯讀查詢無需簽名或送交易。產品需求見 [plans/](plans/README.md)，簽名邊界與金鑰操作見 [docs/signing/](docs/signing/README.md)。

## Agent Plugin（技能包）

本倉同時是 Agent Plugins 1.0.0 技能包：根目錄 [`plugin.json`](plugin.json) 為 canonical manifest（名稱 `kamino-agent-plugin`），英文技能位於 `skills/<name>/SKILL.md`（frontmatter `name` + `description`），並提供 `.claude-plugin/` 與 `.agents/plugins/` 相容 marketplace。技能只引導 agent 呼叫本地 `kamino-agent`／`kamino-signer` binary；不新增 MCP server 或 hooks，不讀取金鑰或 passphrase。內含六個技能：`kamino-agent-install`（clone、鎖定 release build、安裝至 `~/.local/bin` 與驗證）、`kamino-account-binding`（本地唯讀 binding）、`kamino-portfolio`（唯讀 `query`／`positions`）、`kamino-collateral`（`deposit-collateral`／`withdraw-collateral`）、`kamino-debt`（`borrow`／`repay`）、`kamino-signer`（Signer Host 生命週期與明示確認 gate）。結構、邊界、安裝與驗證方式見 [docs/agent-plugin.md](docs/agent-plugin.md)。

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
| [crates/plugins/klend](crates/plugins/klend) | `kamino-agent-plugin-klend` 插件層：KLend 帳戶掃描、解碼、換算、持倉管理四操作計劃與任務狀態機 |
| [crates/plugins/metrics](crates/plugins/metrics) | `kamino-agent-plugin-metrics` 插件層：metrics 補充查詢、來源品質判斷與任務狀態機 |
| [crates/plugins/scope](crates/plugins/scope) | `kamino-agent-plugin-scope` 插件層：Scope OraclePrices 唯讀解碼 task machine 與受檢價格事實（只依 kernel、data） |
| [crates/plugins/rpc](crates/plugins/rpc) | `kamino-agent-plugin-rpc` 插件層：通用 JSON-RPC 交換、逾時／速率限制／錯誤分類、單端點持倉讀取與任務狀態機 |
| [crates/plugins/solana-tx](crates/plugins/solana-tx) | `kamino-agent-plugin-solana-tx` 插件層：canonical 交易編譯、v0／ALT 解壓縮、1,232-byte 界限、message digest 與簽名組裝驗簽 |
| [crates/plugins/tx-submit](crates/plugins/tx-submit) | `kamino-agent-plugin-tx-submit` 插件層：`getLatestBlockhash`／`simulateTransaction`／`sendTransaction`／status／rent／fee 呼叫與分類，只送凍結已簽 bytes |
| [crates/plugins/signer-client](crates/plugins/signer-client) | `kamino-agent-plugin-signer-client` 插件層：Unix sign socket 協議 client（`GetIdentity`／`SignMessage`）；不含金鑰、passphrase、OpenSSL 或 control protocol |
| [crates/plugins/openssl-signer](crates/plugins/openssl-signer) | `kamino-agent-plugin-openssl-signer` 插件層：OpenSSL EVP Ed25519 加密 PKCS#8 解密／簽名、key-file 權限與 zeroizing passphrase；只由 Signer Host 使用 |
| [crates/plugins/store](crates/plugins/store) | `kamino-agent-plugin-store` 插件層：本機設定唯讀查詢與跨行程鎖定條件寫入、v2 preview 紀錄 CAS 儲存，不依賴 host 或其他插件 |
| [crates/plugins/terminal](crates/plugins/terminal) | `kamino-agent-plugin-terminal` 插件層：終端機輸入驗證、持倉管理 argv／輸出契約與文字／JSON 報告投影 |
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

唯讀及 binding CLI 指令為 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>`、`--config <id>`，以及端點覆寫旗標 `--rpc-url`、`--portfolio-url`、`--metrics-url`。Host wiring 測試位於 `crates/host/cli/tests/wiring.rs`，以腳本化任務機器替身驗證派發順序、傳值與生命週期；元件與插件規則分別在其所屬層各 crate 測試，黑箱驗收位於 `crates/host/cli/tests/acceptance.rs`。

### KLend 持倉管理指令（v2；D1 B 已批准）

本節說明四個 v2 持倉管理指令：`deposit-collateral`、`withdraw-collateral`、`repay`、`borrow`。唯讀查詢與 binding 行為不變。

#### 目前批准狀態（2026-12-25 董事長批准）

- **D1 B**：主網可明示 `--execute --confirm-digest <64 hex>` 真送出，但只屬**非 Scope 舊路徑**且由受版本審查的 production constructor 授權；所有 Scope 或 stale／Farm 受限計劃一律只准 `SimulationOnly`，即使持有舊有效確認，`--execute` 重規劃出受限計劃即以 `ExecutionDisabled`（exit 1）拒絕零效果。**預設（不帶模式旗標）與 `--simulate-only` 只模擬，不簽名、不送出、不開啟 signer socket**。董事長已知模擬到成交之間的程式、配置、預言機、利息與並行操作差異風險；D1 B 是明文批准，不是 runtime 可由 URL／環境／編譯旗標提升的權限。主網無簽模擬成功（T48）不等於真簽名／送出已驗。
- **D2 A**：唯一送出語法是原命令加 `--execute --confirm-digest <64 hex>`；**舊式 TTY 確認與單一 `--confirm-digest`（舊 digest）流程已失效**，舊 v1 digest 不再有效。`--yes`、TTY 互動確認、stdin、環境變數或混用模式均不得授權送出。
- **D3 A**：`borrow` 允許在已有抵押的本人既有 obligation 上**首次借入新 reserve**（首借新 reserve），首借與追加套用同一完整風險檢查；仍不得自動建立新 obligation。
- **D4 A**：`repay` 為**定額還款**，`--liquidity-base-units <N>` 是本次最高扣款上限，按執行時債務與協議取整計算實扣與餘額；**不支援 `repay --all`**。

#### 命令語法與 help

```text
kamino-agent deposit-collateral  --market <account> --reserve <account> --liquidity-base-units <N> [options]
kamino-agent withdraw-collateral --market <account> --reserve <account> (--collateral-base-units <N> | --all) [options]
kamino-agent repay               --market <account> --reserve <account> --liquidity-base-units <N> [options]
kamino-agent borrow              --market <account> --reserve <account> --liquidity-base-units <N> [options]
```

共用選項：`--obligation <account>`、`--wallet <address>`、`--json`、`--network <mainnet-beta>`（只支援 `mainnet-beta`）、`--config <id>`（預設 `default`）、`--rpc-url <url>`、`--signer-socket <path>`（**execute-only**）、`--simulate-only`、`--execute --confirm-digest <64 hex>`、`--help`/`-h`（`help` 亦可）。

- `--wallet` 未提供時只讀目前 scope binding（持倉管理流程不修改 binding）；明示 `--wallet` 優先且不改 binding。
- `--help`/`-h`/`help` 由實際 CLI 輸出四個命令、模式、digest 旗標、單一端點優先序，以及「RPC 端點會看到公開錢包地址與交易意圖」的隱私說明。
- 明示數量 `N` 必須是 canonical ASCII 十進位整數 `1..=18446744073709551614`（拒絕對正負號、浮點、指數、前導零、空白、溢位與 `u64::MAX`）；`deposit`/`repay`/`borrow` 使用 `--liquidity-base-units`，`withdraw-collateral` 使用 `--collateral-base-units` 或 `--all`。單位互斥（`--all` 只允許 `withdraw-collateral`；`repay` 沒有 `--all`；`deposit` 沒有 `--all`）且未知旗標一律拒絕。
- `--yes`/`-y`、重複選項、舊 `--obligation-id`/`--obligation-tag`、跳過模擬旗標均不存在；語法錯誤只寫 stderr 並以 exit 2 結束，不輸出偽造報告。

#### 預設模擬、明示執行與公開 RPC 隱私

- 無模式旗標與 `--simulate-only` 完全等效：讀取單一 RPC、建立計劃、估費／租金、呼叫 `simulateTransaction`（完整含占位簽名的 v0 交易、`sigVerify:false`、`replaceRecentBlockhash:false`、commitment `confirmed`），輸出 `tx-output/v2` 的 `status=simulated`（`submitted=false`、`signature=null`）後結束；TTY 不詢問，管線與 JSON 行為相同，**不讀取或開啟 signer socket（即使已設定 `--signer-socket` 或 `KAMINO_SIGNER_SOCKET`）**，也不呼叫 `sendTransaction` 或 `getSignatureStatuses`。
- 只模擬仍會向選定 RPC 提交**公開錢包地址、market／obligation／reserve 地址與交易意圖**；預設 RPC 是公開主網端點 `https://api.mainnet-beta.solana.com`。help、錯誤與報告不輸出 RPC 憑證、原始 RPC body、socket 路徑或完整簽名交易。
- **RPC 優先序**：`--rpc-url` > `KAMINO_RPC_URL` > 內建預設 `https://api.mainnet-beta.solana.com`。三層各自 trim；空白候選跳過；**首個非空候選若無效即立刻報錯（exit 2），不降級到較低優先序或預設**。URL 必須是 `http(s)`、有合法 host/port、不得含片段、內嵌帳密、反斜線或控制字元。只支援 `mainnet-beta`，其他網路在 I/O 前拒絕；帳戶掃描、帳戶批次、費用、租金、blockhash、模擬、送出與狀態查詢全部共用同一不可變端點，不靜默切換或重試到其他端點。
- `--portfolio-url`／`KAMINO_PORTFOLIO_URL` 與 `--metrics-url`／`KAMINO_METRICS_URL` 只供唯讀 `query`／`positions` 使用，不參與四個持倉管理指令，也不作寫入或模擬端點。
- **唯一送出語法**：使用完全相同參數重跑，並同時加上 `--execute --confirm-digest <64 hex>`。只給其中之一、與 `--simulate-only` 混用、使用舊 TTY 確認、`--yes`、stdin 或環境授權均在解析階段拒絕（exit 2）。沒有跳過模擬的開關。正式 D1 B 接線只在受版本審查的 production constructor 中授權；未授權的 Host 組裝遇到完整 execute 會以 `ExecutionDisabled`（exit 1）拒絕且零 signer、零送出。
- **Signer socket 選擇**：`--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET`；僅 execute 模式解析與連線，預設／simulate 模式忽略。路徑必須為絕對路徑、長度 ≤107 bytes、無空白或 NUL。CLI 只連**獨立 sign socket** 的 `GetIdentity`／`SignMessage`，**不連 control socket**、不接收金鑰路徑或 passphrase、不依賴 OpenSSL；sign socket 與 control socket 分離（完整見 [docs/signing/README.md](docs/signing/README.md) 與 [docs/signing/signer-host.md](docs/signing/signer-host.md)）。

#### 確認 digest、300000 ms TTL、過期與倒時

- 確認 digest 的 domain 為 `kamino-write-confirmation/v2`，是 canonical v2 payload 的 SHA-256；payload 固定欄序與長度前綴、整數固定寬度大端、地址用原始 bytes，綁定政策版本 `2`、操作、網路／scope、wallet／預期 signer／payer、market、obligation 或 Vanilla 建立詳情、reserve、mint／decimals／token programs、單位與數量（含 `--all` 解出實數）、收付／費用／租金帳戶與上限、每個 program／meta／flags／data、報價、風險值與上下限、時限與 nonce。觀察 slot、blockhash、request id、RPC 憑證與輸出格式不作授權欄位。
- 每次模擬成功由 Host 注入 `issuedAt`、隨機 nonce 與 `expiresAt = issuedAt + 300000 ms`；**TTL 固定 300000 ms（300 秒）**，完整 300 秒即過期（`now >= expiresAt`），並拒絕 `now < issuedAt` 的**時鐘倒退（倒時）**。報告以 RFC3339 UTC 毫秒輸出 `expiresAt`，warning 含 `PreviewExpiresIn300Seconds`；未持久化成功時仍回 `simulated` 但無可用 digest 並帶 `PreviewUnavailable` 警告，執行必拒絕。
- preview 存在本機 `position-previews/v2/<digest>.json`（`position-previews`／`v2` 目錄 0700、檔案 0600、跨程序鎖、exclusive create、原子替換與 revision CAS，只有一個程序可 claim 成功）；只存公開 canonical payload、狀態與可查簽章，不含私鑰或完整簽名交易。digest 是內容識別，不能代替 signer 或防範同 UID 惡意程式。
- 執行時必須先取回原紀錄，核對狀態 `Available`、digest 與原 payload 逐 byte 一致、原始 `issuedAt`／`expiresAt`（不重設 TTL、不換 nonce、沿用原時限）、未過期且未倒時；任何變造、過期、已用、損壞或時鐘倒退均以 `ConfirmationExpired`／`PreviewConsumed`／`ConfirmationDigestMismatch` 等拒絕並為 `needs_preview`（exit 1、`submitted=false`、無簽章）；舊 v1 digest 不再是可用確認。

#### 執行、簽名、送出與查簽章

- 授權執行流程：`LoadOriginal → ValidateOriginal → Replan（重新掃描與重建）→ Resimulate（新 blockhash、重估費租、每次 execute 都重模擬）→ ReadyToSign`。交易為單筆 v0、≤1,232 bytes；網路費上限 5,000 lamports、租金上限 10,000,000 lamports（超限 `FeeExceeded`／bounds 拒絕），簽前 blockhash 或高度變更只能有限次回到重建重模擬，不得沿用舊交易。
- 模擬與費用合格後，以 `GetIdentity` 要求 protocol v1、`provider=openssl`、`network=mainnet-beta`、`state=unlocked`、Ed25519 公鑰等於 wallet；再以 CAS 將 preview 由 `Available` 轉 `Claimed`（鎖內重查期限），只簽一次精確 message bytes；本地嚴格驗簽、公鑰符合預期後凍結 signed bytes 並持久記錄 signature。錯簽、錯公鑰、鎖定、未知 provider 或費用失敗都在簽前停止，零送出。
- 送出只呼叫一次 `sendTransaction`：base64 signed bytes、`skipPreflight=false`、`preflightCommitment=confirmed`、`maxRetries=0`；回傳 signature 必須等於本地簽章。送出後只可明示重送**同一份凍結 bytes**，初送外最多兩次（合計最多三次送出），且不得重簽、重建、換 blockhash 或換交易；`processed` 只查詢不重送。
- 簽名後或結果不明時，以本地保存的 signature 呼叫 `getSignatureStatuses`（`searchTransactionHistory: true`）核查：
  ```json
  {"jsonrpc":"2.0","id":1,"method":"getSignatureStatuses","params":[["<base58-signature>"],{"searchTransactionHistory":true}]}
  ```
  **只有 `confirmed` 或 `finalized` 且 `err=null` 才能產生 `confirmed`（`submitted=true`、exit 0）；`processed` 永不當成交。** 鏈上明確錯誤為 `failed`（`submitted=true`、保留 signature、exit 1）；送出前明確被拒為 `rejected`（`submitted=false`、無 signature、exit 1）；逾時、回應矛盾、查無、耗盡或有先前不確定傳送，一律為 `unknown`（`submitted=null`、保留本地 signature、exit 1）。`unknown` 紀錄即使超過 TTL 仍保留供查詢；先以同一 signature 查 `getSignatureStatuses` 再決定，不得自動重簽，不得在未達 `confirmed`／`finalized` 且 `err=null` 前宣稱成交。

#### 四個操作與 D1–D4 邊界

- `deposit-collateral --liquidity-base-units <N>`：從本人 SPL underlying 存入抵押品；`minted_collateral = floor(N × collateral_supply / total_liquidity)`，實扣 `actual_liquidity = ceil(minted_collateral × total_liquidity / collateral_supply) ≤ N`。無持倉且未指定 `--obligation` 時可原子建立 Vanilla `tag=0, id=0, seed1=seed2=default` obligation（必要時同交易 `initUserMetadata`＋`initObligation`；PDA 已佔用、UserMetadata 不符、rent 查詢失敗或 SOL 不足均拒絕）；`withdraw`／`repay`／`borrow` 永不自動建立 obligation。
- `withdraw-collateral (--collateral-base-units <N> | --all)`：輸入 cToken 最小單位或該 reserve 的完整現有 cToken `--all`（不是有債時的最大安全量，亦不自動縮量）；`expected_liquidity = floor(collateral × total_liquidity / collateral_supply)`。超額、缺 ATA、排隊、cap 不足、提後不健康／LTV 惡化即拒絕；最後無債全取會標示 `ObligationWillClose`／`closesObligation` 警告與 rent 變更，不默默關倉。
- `repay --liquidity-base-units <N>`（**D4 A**）：對既有同 reserve 正債 `d`，`N` 為最高扣款上限，`settle = min(N, d)`，`base = ceil(settle)`，`penalty = ceil(settle × 適用的提前還款率)`，實扣 `base + penalty`，餘債 `d - settle`。超過當下可償額（`N > ceil(d)`）、無債（`NoDebt`）、超餘額、實扣超 `N`、尾債低於最低淨值或 LTV 惡化均拒絕；不改量、不代還、不建倉、不建來源 ATA、不承諾結清；`repay --all` 無效。
- `borrow --liquidity-base-units <N>`（**D3 A**）：需本人既有且有抵押的 obligation（`V > 0`），可首次新增該 reserve 的 debt slot（首借新 reserve，需空位），追加則核對到期、原債與 referrer。`N` 為錢包實收淨額，`Exact(N)` 不可改量；費率為 0 時費用 0，否則 `f = max(N × rate, 1)`、`g` 為協議取整費用，`g >= N` 拒絕，新增總債為 `N + g`，本人 ATA 淨增 `N`；協議費、referrer 與費用拆卸均列入報告。超借款上限、可用流動性不足、borrow cap、禁借、obsolete/deleveraging、到期、群組限制、利用率上限、借後 `D0 >= V` 或 LTV 超過 unhealthy 門檻即拒絕。

#### 輸出 `tx-output/v2` 與 v1 遷移

- 單一 `tx-output/v2`（schema 見 [contracts/position/tx-output-v2.schema.json](contracts/position/tx-output-v2.schema.json)）：文字與 JSON 都由同一封存 `PositionReport` 產生，JSON 必有 `schemaVersion`、`policyVersion`、`command`、`mode`、`status`、`submitted`、`signature`、`network`、`wallet`、`expectedSigner`、`market`、`obligation`、`action`、`reserve`、`mint`、`amount`、`accounts`、`quote`、`fees`、`rent`、`totalRentLamports`、`risk`、`simulation`、`warnings`、`confirmationDigest`、`expiresAt`、`error`、`nextAction`、`missingReasons`。
- 金額、費率、租金、slot、時戳與大整數均為精確十進位字串；未知選填欄位為 `null` 並在 `missingReasons` 說明原因。`submitted=false` 表示未送出、`true` 表示已受理、`null` 表示送達未明。
- `status` 為 `simulated`、`confirmed`、`refused`、`simulation_failed`、`needs_preview`、`failed`、`rejected`、`unknown`。**exit code**：`simulated` 與 `confirmed` 為 `0`；`refused`、`simulation_failed`、`needs_preview`、`failed`、`rejected`、`unknown` 為 `1`；語法／help 以外錯誤只在 stderr，語法錯誤為 `2`（help 為 `0`）。輸出不得含私鑰、passphrase、RPC 憑證、原始 URL、socket 路徑或完整簽名交易。
- **v1 → v2 遷移**：
  - 舊 `deposit-collateral`/`withdraw-collateral` 的 TTY 互動確認與單一 `--confirm-digest <hex>` 流程已移除（D2 A）；舊 v1 digest 不再有效，必須重新產生 v2 preview。舊腳本改為：先以原參數執行一次取得 `tx-output/v2` 的 `status=simulated`、`confirmationDigest`、`expiresAt`（確認金額、費用、風險與 TTL 未過期），再由持有人明示以完全相同參數加上 `--execute --confirm-digest <64 hex>` 重跑。只有 `status=confirmed` 可入帳；`unknown` 先以報告 `signature` 查 `getSignatureStatuses` 再決定。
  - 輸出由舊 `tx-preview/v1`／`tx-output/v1` 改為單份 `tx-output/v2`：舊 `{"schemaVersion":"tx-preview/v1"}` 無 `status`，新文件必有 `schemaVersion:"tx-output/v2"`、`mode`、`status`、`submitted`、`signature`、`confirmationDigest`、`expiresAt`、`error`、`nextAction` 與 `missingReasons`；例如 `repay` 模擬成功包含 `"mode":"simulate","status":"simulated","submitted":false,"signature":null,"command":"repay","amount":{"unit":"liquidity-base-units","value":"40"},"quote":{"kind":"repay","requestedCap":"40","settledDebt":"40","actualDebit":"40"}`；執行成功則是 `"mode":"execute","status":"confirmed","submitted":true,"signature":"<base58>"`。唯讀查詢與 binding 的 `cli-output/v1` 不變。

#### Scope 預言機定價與只模擬模式（2026-12-26 增補）

完整限制、版本相容範圍、`tx-output/v2` 無可用確認範例與合成重播說明見 [docs/position-scope.md](docs/position-scope.md)。摘要：

- 只支援本倉公開證據核實的 Scope 單段 spot／TWAP（`scope-types 1.0.0`、feed owner `HFn8Gn…9MF2fWJ`、28,712 bytes、discriminator `598076dd0648b492`、共用 feed 兩條單段鏈）；多段、Switchboard、同一 reserve 混配或其他鏈形拒絕，Pyth-only 原路徑不變。價格時效只取自同一最終批次 B 的 Clock，不可用本機時間、`getBlockTime` 或舊價。
- 任何存款／借款／非目標 reserve／新建目標依賴 Scope 時，用量上限為 **SimulationOnly**：預設與 `--simulate-only` 只做恰一次 `simulateTransaction`，輸出 `status=simulated`、`submitted=false`、`signature=null`、`confirmationDigest=null`、`expiresAt=null`、`nextAction=null`、warnings 含 `SimulationOnly`，**不寫入可執行 preview**、不連 signer、不送出、不查 status。
- 即使持有舊的有效非 Scope 確認，`--execute --confirm-digest <64 hex>` 重規劃出 Scope（含只有非目標 reserve 依賴 Scope）時，必須在簽名前以 `ExecutionDisabled`（exit 1）拒絕，原 preview 與所有 signer／簽名／送出／status／preview 寫入維持 0 效果。
- 非受檢舊路徑（非 Scope、新倉、legacy）維持原拒絕：stale、Farm、緊急停用、缺價、無債、額度不足、提後不健康、超額還款、交易過大等拒絕碼保留；Scope 本身不放寬倉位或風險政策。既有倉 Scope 受檢 stale／Farm 只模擬擴充（明示 stale 刷新安全條件、V2 Farm 自動同步、UserState 已存在無 Init、目標 debt farm 拒絕、非目標 stale Scope 准入、無支援獨立 Farm 操作）見 [docs/position-stale-farm.md](docs/position-stale-farm.md)，全程只准 `SimulationOnly`，舊有效確認重規劃出受限計劃一律以 `ExecutionDisabled` 拒絕。T47 離線合成四操作重播與 T29/T37 合成劇本均正確標示 `synthetic: true`，不代表主網成功。T48 已驗收主網**無簽模擬**事實：原錢包／market／obligation／USDC 目標 `withdraw-collateral --collateral-base-units 1000` 及另存 `deposit-collateral --liquidity-base-units 100` 成功（exit0、`status=simulated`、`submitted=false`、signature／confirmationDigest／expiresAt／nextAction 全 null、warnings 含 `SimulationOnly`、零 signer/send/status、無 preview 落盤、恰一次 `simulateTransaction`、Farm 回讀通過）；其餘原案 `deposit-collateral 1000` → `InsufficientAmount`、`repay 1000` → `NoDebt`、`borrow 1000` → `NetValueRemainingTooSmall`（exit1 完整報告、零模擬／簽送／preview）。**主網真簽名／送出／上鏈仍未證**（D1 B 真送出只屬非 Scope 舊路徑 production constructor，主網無簽模擬成功不等於真送出已驗）；主網手動 smoke 仍為 `KAMINO_RUN_MAINNET_SMOKE=1` ignored／非發布門檻。
- 離線合成完整劇本位於 `fixtures/rpc/position-scope-mainnet/replay/{deposit,withdraw,repay,borrow}.json`（manifest `fixtures/klend/position/scope/cli/manifest.json`，全部明列 `synthetic: true`），經正式 Host、真插件、隔離 transport 重播並由 `crates/host/cli/tests/position_scope_cli.rs` 檢核；T29 原檔 SHA-256／內容不變，最終 GMA 以 Q／O／K 分層重播，T28 原錄製保留歷史前綴回歸。T47 另建 stale／Farm 四操作合成劇本於 `fixtures/rpc/position-farm-mainnet/replay/`（manifest `fixtures/klend/position/scope/farm-cli/manifest.json`，明列 `synthetic: true`），真 T40 raw bytes 與合成 simulation 回覆分區標記互不冒充，T40/T28/T29/T37/T38 原件保留；詳見 [docs/position-stale-farm.md](docs/position-stale-farm.md)。

#### 公開範例 obligation 與市場

- 範例錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`：
  - 市場 `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`：obligation `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`，有一個 USDC deposit reserve `D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59` 及一個 cbBTC borrow reserve `37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK`。
  - 市場 `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`：obligation `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`，有一個 USDC deposit reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`，無 borrows。
- 無 obligation 範例錢包 `4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a`（市場 `7u3He…`）用於自動建立 Vanilla obligation 案例（合成公開 fixture 記錄預期 PDA／UserMetadata PDA）。公開範例錢包在每個 market 各只有一個 obligation，因此省略 `--obligation` 時會走既有 obligation 路徑，不建立新 obligation。

目標選擇、建立與 fail-closed：

- `--obligation` 指定時必須存在、owner 等於確認錢包、market 等於 `--market`；不存在回 `ObligationNotFound`，不在指定地址建立新 obligation。未指定時做完整 wallet-owned obligation 掃描（KLend program id + wallet owner + market filter，保留 context slot）：完整掃描且 0 個時只有 `deposit-collateral` 可規劃建立；恰 1 個沿用；多於 1 個回 `MultipleObligationsInMarket` 必須明示；掃描失敗／截斷／缺 context slot／任一帳戶解碼失敗回 `ObligationDiscoveryIncomplete`，絕不當成 0。
- Vanilla 只支援 `tag=0, id=0, seed1=seed2=default`；PDA `obligation_pda = find_program_address([&[0u8], &[0u8], owner, market, default, default], KLEND_PROGRAM_ID)`、`user_metadata_pda = find_program_address([b"user_meta", owner], KLEND_PROGRAM_ID)`；PDA 已佔用回 `ObligationPdaOccupied`。UserMetadata 不存在時同交易先 `initUserMetadata`（`user_lookup_table=default`），存在但 owner／解碼不符回 `UserMetadataInvalid`。
- Rent 以 `getMinimumBalanceForRentExemption` 查詢 `UserMetadata` 1032 bytes（如需）與 `Obligation` 3344 bytes；查詢失敗回 `RentEstimateUnavailable`（不默認 0），SOL 不足回 `InsufficientRentBalance`；rent 明細、總額與 slot 列入報告並綁入 digest。
- 交易骨架使用固定 KLend program `KLend2g3cP87fffoy8q1mMqGKjrxjC8boSyAYavgmjD`、ComputeBudget、必要初始化／ATA、去重刷新所有涉及 reserve、refreshObligation 與單一 V2 主指令（`depositReserveLiquidityAndObligationCollateralV2`、`withdrawObligationCollateralAndRedeemReserveCollateralV2`、`repay` V2、`borrow` V2）；未知程式、額外指令、未驗證 ALT、opaque KTX base64 或需額外簽名一律拒絕，不拆交易、不簽 opaque。
- Fail closed（固定錯誤碼、不簽名、不送出）：obligation 建立失敗（`ObligationPdaOccupied`、`UserMetadataInvalid`、`InsufficientRentBalance`、`TransactionTooLarge`）；deposit `DepositLimitExceeded`、`DepositDisabledOutsideElevationGroup`、`SameElevationGroupMismatch`、`MaxReservesAsCollateral`、`WorseLtvBlocked`、`NetValueRemainingTooSmall`；withdraw health／LTV 錯誤、`InsufficientLiquidity`、`WithdrawQueueRequired`、`WithdrawalCapReached`、`ObligationCollateralEmpty`、`ObligationInObsoleteReserve`；repay `NoDebt`、`RepayExceedsDebt`、`RepayCapExceeded`；borrow `BorrowTooSmall`、`BorrowLimitExceeded`、`BorrowDisabled`；reserve／obligation stale、`ReserveObsolete`、`ReserveVersionMismatch`、`ReserveEmergencyMode`、`ObligationStale`；未支援 farm／extension、缺 source／destination ATA、rent 查詢失敗、price invalid、quote 超出 bounds `BoundsExceeded`、模擬失敗或 log 錯誤、`FeeUnavailable`／`FeeExceeded`；signer `SignerUnavailable`／`SignerLocked`／`SignerProviderUnsupported`／`HardwareSignerUnavailable`／`SignerIdentityMismatch`／`SignerDenied`；blockhash 過期（簽名前有限次重建重模擬；簽名後不送出、不重簽，保留本地 signature 並以 `unknown` 查核）。

#### Signer Host 快取解鎖生命週期與安全限制

目前的 Signer 形態是獨立本地 `kamino-signer` 行程＋Unix sign socket 與 control socket，CLI 不讀金鑰、不連 control socket。簡要生命週期（完整文件見 [docs/signing/signer-host.md](docs/signing/signer-host.md)）：

- `kamino-signer serve --socket <sign.sock> --control-socket <control.sock> --key <enc.pem> --public-key <base58> [--idle-timeout 300]` 啟動為 `Locked`，不讀 passphrase、不解密；`GetIdentity` 可回公開 identity／provider／state，`SignMessage` 回 `SignerLocked`。
- `kamino-signer unlock --control-socket <control.sock> [--passphrase-fd <n>]` 從 `/dev/tty`（關閉 echo）或繼承數字 fd 讀 passphrase，經 control socket 送一次 `Unlock`；兩端立即 zeroize。不接受 passphrase 字串 argv、env 或檔案。`kamino-signer lock` 明確鎖定；`kamino-signer status` 查詢 `locked`／`unlocked`。
- 解鎖成功驗證解密公鑰等於 `--public-key` 才快取 `EVP_PKEY`；`Unlocked` 時只有成功簽名會重置 idle deadline（預設 idle timeout 300 秒，允許 1–86400 秒）。explicit lock／idle timeout／SIGTERM／SIGINT／金鑰檔變更（inode／mtime／size 等快照改變）都會 drop `EVP_PKEY`、清除快取並回 `Locked`。
- 解鎖失敗累計次數（預設 5 次）後進入冷卻（預設 30 秒，`TooManyUnlockAttempts`），期間不做解密；OpenSSL 失敗只回固定碼，不回顯 stderr。
- socket 都位於 0700 目錄、socket 檔 0600、accept 時檢查 peer UID；sign socket 只收 `GetIdentity`／`SignMessage`，control socket 只收 `Unlock`／`Lock`／`Status`；protocol `provider` 欄位含 `openssl | hardware`，`hardware` 只保留 enum 與錯誤碼，目前 fail closed 不實作。
- 安全限制：金鑰檔必須 regular file（非 symlink）、owner／0600、絕對路徑，父目錄 0700；Signer Host 啟動設 `RLIMIT_CORE=0`，passphrase 嘗試 `mlock`（盡力）並 zeroize。`Unlocked` 期間 `EVP_PKEY` 在 Signer Host 記憶體，同 UID 惡意程式若可 ptrace／讀取行程記憶體仍有窗口風險；swap／休眠／備份與同 UID control socket 存取無法完全阻止，若需更強隔離請以獨立 OS 使用者執行 Signer Host；不使用 OS keychain、不支援硬體錢包。詳細操作、format 與限制見 [docs/signing/](docs/signing/README.md)。

#### 測試、離線政策與主網手動 smoke

- 預設測試全程離線：使用 fake signer server（執行時動態產生測試金鑰）、scripted RPC／時間／sleeper 與合成公開 fixtures（`fixtures/klend/`、`fixtures/rpc/`、`fixtures/transactions/`）；不讀真金鑰、不連網、不碰 keychain。相關驗收位於 `crates/host/cli/tests/{position_cli,position_modes,position_flow,position_execute,position_replay,position_tracking,position_endpoint,position_scope_cli,position_scope_capture,position_docs,write_acceptance,write_wiring,write_boundaries,signer_boundary_audit}.rs`、`crates/plugins/terminal/tests/{position_cli,write_projection}.rs` 與各插件自身測試；CLI 不讀金鑰的相依樹／binary 符號／原始碼／repo 秘密掃描由 `write_boundaries.rs` 與 `signer_boundary_audit.rs` 斷言。
- 主網 smoke：`crates/host/cli/tests/mainnet_smoke.rs` 內兩個測試皆為 `#[ignore = "requires network; opt in with KAMINO_RUN_MAINNET_SMOKE=1"]`，**手動設定 `KAMINO_RUN_MAINNET_SMOKE=1` 才執行，未設定時只印跳過訊息**；兩者分開：既有唯讀查詢 smoke 與 KLend collateral 未簽交易**模擬** smoke。手動 smoke **不得納入 CI 或發布門檻**，預設 `cargo test` 不執行。
  - 既有唯讀查詢 smoke（`mainnet_smoke_query_returns_parsed_report_without_stub_failures`）：

    ```sh
    KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p kamino-agent-host --test mainnet_smoke -- --ignored --exact mainnet_smoke_query_returns_parsed_report_without_stub_failures --nocapture
    ```

    可用 `KAMINO_SMOKE_WALLET` 覆寫公開錢包；測試使用暫存設定目錄、只讀、不簽名、不送交易、不需 keychain 憑證，只斷言報告可解析且無舊 URL／404／認證失敗，不設市場數值或延遲 parity 門檻。
  - KLend collateral 模擬 smoke（`mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing`）：

    ```sh
    KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p kamino-agent-host --test mainnet_smoke -- --ignored --exact mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing --nocapture
    ```

    只透過公開 `RealTaskRunner`／`HostTasks` 的模擬能力讀取公開 mainnet 帳戶、建立 canonical `TransactionPlan` 與未簽 v0 message，再呼叫 `simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`）；**不讀金鑰、不連 signer、不簽名、不送出，也不呼叫 status**（測試內建 recording transport 只允許讀取／模擬方法，絕不出現 `sendTransaction` 或 `getSignatureStatuses`）。公開參數可用環境變數覆寫：`KAMINO_SMOKE_WALLET`（預設 `Cv4Yf4…9zo9r`）、`KAMINO_SMOKE_MARKET`（預設 `7u3He…5PfF`）、`KAMINO_SMOKE_OBLIGATION`（預設 `FWNcAv…qFNh`）、`KAMINO_SMOKE_RESERVE`（預設 `D6q6…gJ59`）、`KAMINO_SMOKE_OPERATION=deposit|withdraw`（預設 `deposit`；withdraw 需 `KAMINO_SMOKE_COLLATERAL_BASE_UNITS` 或 `KAMINO_SMOKE_ALL=1`）、deposit 金額 `KAMINO_SMOKE_LIQUIDITY_BASE_UNITS`（預設 `1000000`），以及 `KAMINO_RPC_URL` 覆寫公開 mainnet RPC 端點。**提前拒絕（例如 reserve stale、farm collateral、PDA／layout 驗證不符或 quote 條件不滿足）會標為 `status=incomplete_simulation`（未完成模擬）；RPC 程式模擬 `err` 標為 `status=simulation_failed`（模擬失敗）；只有 `SimulationOutcome::Passed` 才印 `status=passed` 與 `simulation smoke ok:`。** 結果只作人工觀察，不阻擋發布，不設價格／延遲 parity 門檻。
- 預設 `cargo test --locked --workspace --all-targets` 不執行任何 `#[ignore]` 網路測試、不讀真金鑰、不連網、不碰 OS keychain；CI 亦不執行主網 smoke。

### 真實外部來源與端點參數

`RealTaskRunner::live` 以 `ureq`（含 rustls TLS）注入三類外部讀取埠，全部唯讀；只支援 `mainnet-beta`，`devnet` 與 `testnet` 一律回報 `UnsupportedNetwork`，在送出任何 HTTP 或 RPC 請求前終止（零請求），也不會默換主網。預設端點或明示覆寫端點連線失敗、逾時、429、截斷或壞回應仍按規則成為部分或失敗缺口，不改用其他端點。

唯讀查詢端點的覆寫優先序三者一致：**CLI flag > 環境變數 > 內建預設**。空白（或只有空白字元）的 flag／環境變數不覆寫成空端點，會落到下一個優先序或內建預設；持倉管理四個指令的端點與首個非空無效不降級規則見上節。`--portfolio-url` 與 `--metrics-url` 只覆寫 base URL，實際 path 與 query 由插件附加，且只供查詢。

| 來源 | CLI flag | 環境變數 | 內建預設 | 端點與行為 |
| --- | --- | --- | --- | --- |
| RPC／KLend 帳戶掃描 | `--rpc-url <mainnet-rpc-url>` | `KAMINO_RPC_URL` | RPC URL `https://api.mainnet-beta.solana.com` | JSON-RPC POST、有界逾時；掃描 KLend 帳戶與 reserve。重試與指數退避由 Host 在任務狀態表外排程；連線失敗、逾時、429、截斷仍為缺口，不改用其他端點；持倉管理共用同一端點且首個非空無效不降級。 |
| Portfolio API | `--portfolio-url <mainnet-portfolio-api-url>` | `KAMINO_PORTFOLIO_URL` | base URL `https://api.kamino.finance` | 單一 `GET /portfolio/{wallet}`，一次回應全部 8 個 sections（`lending`、`multiply`、`leverage`、`earn`、`privateCredit`、`liquidity`、`staking`、`withdrawTickets`）；無分頁、無 cursor。HTTP 失敗、404、429、壞 JSON、section errors 與 stream-held 均保留為部分或失敗缺口，不會變成空集合。只供查詢。 |
| Metrics API | `--metrics-url <mainnet-metrics-api-url>` | `KAMINO_METRICS_URL` | base URL `https://api.kamino.finance` | 依 source-map／field catalog 以五個真實端點補讀 metrics（見下）；保留 truncatedHistory、pending、not-applicable、null／缺值與未知期間，不捏造數字或默認期間。只供查詢。 |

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
- 離線測試政策：`cargo test --locked --workspace --all-targets` 全程離線，以固定 `HttpTransport` replay 上述 fixture 與故障注入（HTTP 404/429/500／逾時、壞 shape、缺值、section errors），不連網、不使用真實憑證；CI 不執行網路測試。持倉管理的 v2 schema fixture 為 `fixtures/transactions/position-output.json`，digest 向量為 `fixtures/transactions/position-digest.json`，文件與實際 CLI 一致性由 `crates/host/cli/tests/position_docs.rs` 驗證。
- 預設 `cargo test --locked --workspace --all-targets` 不執行任何 `#[ignore]` 網路測試、不讀真金鑰、不連網、不碰 OS keychain；CI 亦不執行主網 smoke（見上節 opt-in 規則）。
