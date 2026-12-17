# Kamino Agent Plugin

Rust 工作區依五層責任拆分為五個 crate：`kernel`、`data`、`components`、`plugins`、`host`。`host` 提供 `kamino-agent` 執行檔；CLI 啟動時會印出名稱與版本，讀寫唯讀查詢設定，無需簽名或送交易。產品需求見 [plans/](plans/README.md)。

| 路徑 | 層與用途 |
| --- | --- |
| [crates/kernel](crates/kernel) | `kamino-agent-kernel` 形式層：`machine!` 宣告式狀態機與 `data!` 邊界資料巨集，只檢查形式，沒有具體業務名詞或狀態集 |
| [crates/data](crates/data) | `kamino-agent-data` 資料層：跨邊界資料形狀、契約形狀與內嵌契約載入；使用 `data!` 宣告，不持有判斷方法 |
| [crates/components](crates/components) | `kamino-agent-components` 元件層：綁定、查詢、核對與位址驗證等本質業務規則，以及 `binding_flow`、`query_flow`、`reconcile_flow` 與 host-facing 任務狀態機；不依賴或命名任何插件 |
| [crates/plugins](crates/plugins) | `kamino-agent-plugins` 插件層：portfolio、KLend、metrics、store、terminal 的 I/O 邊界、純判斷函式與各自的 `machine!` 任務狀態機；不依賴 host 或其他插件 |
| [crates/host](crates/host) | `kamino-agent-host` 主體層：表驅動 Host 行動者、唯一外部時鐘入口、獨占共用設定寫入授權、逆序資源生命週期、插件組裝 adapter，以及 `kamino-agent` 執行檔 |
| [vendor/klend](vendor/klend) | KLend 原始碼快照，排除於工作區與建置之外。詳見[來源、BUSL-1.1 授權及核驗方式](vendor/README.md) |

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

CLI 指令為 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>` 與 `--config <id>`。Host wiring 測試位於 `crates/host/tests/wiring.rs`，以腳本化任務機器替身驗證派發順序、傳值與生命週期；元件與插件規則分別在其所屬層測試，黑箱驗收位於 `crates/host/tests/acceptance.rs`。
