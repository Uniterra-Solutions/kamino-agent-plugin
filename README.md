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

CLI 指令為 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>` 與 `--config <id>`。Host wiring 測試位於 `crates/host/cli/tests/wiring.rs`，以腳本化任務機器替身驗證派發順序、傳值與生命週期；元件與插件規則分別在其所屬層各 crate 測試，黑箱驗收位於 `crates/host/cli/tests/acceptance.rs`。

### 真實外部來源與端點參數

`RealTaskRunner::live` 以 `ureq`（含 rustls TLS）注入三類外部讀取埠，全部唯讀、只支援 `mainnet-beta`；`devnet` 與 `testnet` 一律回報 `NetworkUnsupported`，且不送出任何 HTTP 或 RPC 請求，也不會默換主網：

| 來源 | 端點設定 | 說明 |
| --- | --- | --- |
| RPC／KLend 帳戶掃描 | `--rpc-url <url>` 或 `KAMINO_RPC_URL` | 預設 `https://api.mainnet-beta.solana.com`；覆寫優先序 flag > 環境變數 > 預設，空白覆寫不覆蓋成空端點。連線失敗、逾時、429、截斷仍為缺口，不改用其他端點。JSON-RPC POST、有界逾時，重試與指數退避由 Host 在任務狀態表外排程。 |
| Portfolio API | `--portfolio-url <url>` 或 `KAMINO_PORTFOLIO_URL` | 預設沿用 `PortfolioConfig` 的 `https://api.kamino.finance`，實際端點為 `GET /portfolio/{wallet}`（只覆寫 base URL，wallet path 由插件附加）。HTTP 失敗、404、429、壞 JSON、section errors 與 stream-held 均保留為部分或失敗缺口，不會變成空集合。 |
| Metrics API | `--metrics-url <url>` 或 `KAMINO_METRICS_URL` | 預設 base `https://api.kamino.finance`；覆寫只換 base，空白覆寫不覆蓋預設，非 mainnet 零請求回報不支援。依 source-map／field catalog 讀取逐帳戶損益、金庫損益、金庫指標、流動性損益與策略指標，保留 truncatedHistory、pending、not-applicable、null／缺值與未知期間，不捏造數字或默認期間。 |

三個端點皆可各自覆寫，逾時採同一有界設定（`HostConfig::with_rpc_timeout`）。Portfolio 與 metrics 插件各自宣告注入的 HTTP 埠，不互相依賴，也不依賴 host 型別；測試全程以固定擷取 JSON 回放與故障注入執行，不連網、不使用真實憑證。`RealTaskRunner::offline` 仍提供明確失敗的離線來源，供既有離線測試使用。
