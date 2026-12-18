# Kamino Agent Plugin

Rust 工作區依五層責任拆分為 12 個 crate，路徑採 `crates/<layer>/<crate>` 配置：`kernel`、`data`、`components`、`plugins`、`host`。`host` 提供 `kamino-agent` 執行檔；CLI 啟動時會印出名稱與版本，讀寫唯讀查詢設定，無需簽名或送交易。產品需求見 [plans/](plans/README.md)。

| 路徑 | 套件與用途 |
| --- | --- |
| [crates/kernel/form](crates/kernel/form) | `kamino-agent-kernel` 形式層：`machine!` 宣告式狀態機與 `data!` 邊界資料巨集，只檢查形式，沒有具體業務名詞或狀態集 |
| [crates/data/shared](crates/data/shared) | `kamino-agent-data` 資料層：跨邊界資料形狀、契約形狀與內嵌契約載入；使用 `data!` 宣告，不持有判斷方法 |
| [crates/components/task-contract](crates/components/task-contract) | `kamino-agent-component-task-contract` 元件層共用契約：僅抽象任務宣告、寫入授權與結果分類型別（不含執行期判斷輔助函式） |
| [crates/components/wallet-binding](crates/components/wallet-binding) | `kamino-agent-component-wallet-binding` 元件層：位址驗證、綁定決策與 host-facing binding 任務狀態機 |
| [crates/components/positions-query](crates/components/positions-query) | `kamino-agent-component-positions-query` 元件層：查詢任務狀態機、覆蓋率縮減、報告封存與 host-facing query 任務 |
| [crates/components/position-reconcile](crates/components/position-reconcile) | `kamino-agent-component-position-reconcile` 元件層：持倉歸屬、去重、衝突、欄位映射與核對任務狀態機 |
| [crates/plugins/portfolio](crates/plugins/portfolio) | `kamino-agent-plugin-portfolio` 插件層：portfolio 外部 I/O 邊界、純判斷與任務狀態機 |
| [crates/plugins/klend](crates/plugins/klend) | `kamino-agent-plugin-klend` 插件層：KLend 帳戶掃描、解碼、換算、純判斷與任務狀態機 |
| [crates/plugins/metrics](crates/plugins/metrics) | `kamino-agent-plugin-metrics` 插件層：metrics 補充查詢、來源品質判斷與任務狀態機 |
| [crates/plugins/store](crates/plugins/store) | `kamino-agent-plugin-store` 插件層：本機設定唯讀查詢與跨行程鎖定條件寫入，不依賴 host 或其他插件 |
| [crates/plugins/terminal](crates/plugins/terminal) | `kamino-agent-plugin-terminal` 插件層：終端機輸入驗證與文字／JSON 報告投影 |
| [crates/host/cli](crates/host/cli) | `kamino-agent-host` 主體層：表驅動 Host 行動者、唯一外部時鐘入口、獨占共用設定寫入授權、逆序資源生命週期、插件組裝 adapter，以及 `kamino-agent` 執行檔 |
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
cargo test --workspace --locked
```

CLI 指令為 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>`、`--config <id>`，以及端點覆寫旗標 `--rpc-url`、`--portfolio-url`、`--metrics-url`。Host wiring 測試位於 `crates/host/cli/tests/wiring.rs`，以腳本化任務機器替身驗證派發順序、傳值與生命週期；元件與插件規則分別在其所屬層各 crate 測試，黑箱驗收位於 `crates/host/cli/tests/acceptance.rs`。

### KLend collateral write commands（P0，離線驗收）

`deposit-collateral` 與 `withdraw-collateral` 只處理 KLend obligation 的抵押品注入／提取；唯讀命令的路由、設定與輸出完全不變。命令參數：

- `deposit-collateral --market <account> --reserve <account> --liquidity-base-units <u64> [--obligation <account>] [--wallet <address>] [--signer-socket <path>] [--confirm-digest <hex>] [--json]`
- `withdraw-collateral --market <account> --reserve <account> (--collateral-base-units <u64> | --all) [--obligation <account>] [--wallet <address>] [--signer-socket <path>] [--confirm-digest <hex>] [--json]`

`--wallet` 未提供時使用唯讀 binding store 的目前綁定（寫入流程絕不修改 binding）。Signer 只透過 Unix sign socket 的公開身分／簽名協議連線：可用 `--signer-socket` 或 `KAMINO_SIGNER_SOCKET` 設定；CLI 不接收金鑰路徑或 passphrase、不依賴 OpenSSL、不連 control socket，且不提供 `--obligation-id`、`--obligation-tag` 或 `--yes`。

流程：第一階段（或 TTY 文字模式）讀取公開 signer identity、KLend 帳戶掃描與 reserve quote，投影 preview 並顯示 exact confirmation digest；`deposit-collateral` 在目標 market 完整掃描證明零個 wallet-owned obligation 且未指定 `--obligation` 時 preview 明示 will-create Vanilla obligation（`tag=0`、`id=0`）、PDA、是否建立 UserMetadata、rent 明細與指令次序（絕不默默建立）；既有 obligation 路徑只含 refresh＋V2 指令。非 TTY／`--json` 需第二階段帶 `--confirm-digest <hex>`；TTY 文字模式需輸入完整 digest 才繼續。確認後先編譯（v0／1,232-byte 檢查）並以 `simulateTransaction` 模擬，通過才以 signer 簽一次；簽名後凍結 signed bytes，只重送同一 bytes、先查 `getSignatureStatuses`，不重簽；模擬失敗、健康／LTV、流動性、queue／cap、farm stake、signer locked／不可用／公鑰不符、送出不明、blockhash 過期等一律 fail closed 並輸出固定錯誤碼的 `tx-output/v1` 報告。`withdraw-collateral` 不會建立 obligation；全額提取且無 borrows 時 preview 警告並在報告記錄 `ObligationClosed`。

P0 不提供真主網送出流程或測試：預設測試全程離線，使用 fake signer server（執行時動態產生測試金鑰）、scripted RPC／時間／sleeper 與合成公開 fixtures（`fixtures/klend/collateral/`）；不讀真金鑰、不連網、不碰 keychain。相關驗收位於 `crates/host/cli/tests/write_acceptance.rs`、`write_wiring.rs`、`write_boundaries.rs` 與 `crates/plugins/terminal/tests/write_projection.rs`。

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
- 離線測試政策：`cargo test --workspace --locked` 全程離線，以固定 `HttpTransport` replay 上述 fixture 與故障注入（HTTP 404/429/500／逾時、壞 shape、缺值、section errors），不連網、不使用真實憑證；CI 不執行網路測試。
- Opt-in 主網 smoke：`crates/host/cli/tests/mainnet_smoke.rs` 預設為 `#[ignore]`，不屬 `cargo test` 或 CI；需要網路時手動執行：

  ```sh
  KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked -p kamino-agent-host --test mainnet_smoke -- --ignored --nocapture
  ```

  可用 `KAMINO_SMOKE_WALLET` 覆寫公開錢包；測試使用暫存設定目錄、只讀、不簽名、不送交易、不需 keychain 憑證，只斷言報告可解析且無舊 URL／404／認證失敗，不設市場數值或延遲 parity 門檻。
