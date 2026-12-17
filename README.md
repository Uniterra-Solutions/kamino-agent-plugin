# Kamino Agent Plugin

目前僅有 Rust 工作區骨架。CLI 啟動時會印出名稱與版本，無需網路或錢包。產品需求見 [plans/](plans/README.md)。

| 路徑 | 用途 |
| --- | --- |
| [crates/cli](crates/cli) | `kamino-agent-cli`，產生 `kamino-agent` 執行檔 |
| [crates/kernel](crates/kernel) | `kamino-agent-kernel` 形式層：宣告式狀態機與邊界資料巨集 |
| [crates/core](crates/core) | `kamino-agent-core` 共用函式庫 |
| [vendor/klend](vendor/klend) | KLend 原始碼快照，排除於工作區與建置之外。詳見[來源、BUSL-1.1 授權及核驗方式](vendor/README.md) |

## 本機開發

使用支援 Rust 2024 edition 的穩定版工具鏈，含 rustfmt 和 Clippy。在根目錄執行以下命令。

```sh
cargo run --locked --bin kamino-agent
cargo metadata --format-version 1 --no-deps --locked
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```
