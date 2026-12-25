# Scope 主網唯讀採集（2026-12-26）

主任依 item 301 董事長選 A 及架構設計司指示，對公開端點 `https://api.mainnet-beta.solana.com` 進行一次唯讀採集；無 signer、無金鑰、無 execute/send/getSignatureStatuses。

- `independent-exploration-capture.json`：原始採集（原始 JSON-RPC 交換、角色依賴、S=485943884、探索最高槽=485943898、F=485943898、單一 getMultipleAccounts(minContextSlot=F) B=485943898、21 個帳戶全部非 null，含 owner/executable/lamports/完整 base64）。四份舊錄製原封不動，本採集不拼接成 CLI 成功。
- `capture-summary.json`：摘要。
- `scope-types-and-feed-decode.json`：scope-types 1.0.0（Kamino-Finance/scope commit 2fb674083e98ced60fc4df95814358926f28ea46，vendor/klend/Cargo.lock:2211,2233-2235）主網 program id、OraclePrices 格式與獨立解碼；feed `3t4JZ...` owner=`HFn8...`、executable=false、28,712 bytes、discriminator 符合；index 13/456（USDC）與 175/462（cbBTC）的價格/時間。
- `cli/`：原四命令以原目標、各 1000、`--simulate-only`、隔離空 HOME、無 signer、無金鑰重跑（歷史舊 CLI）：deposit/withdraw/repay 回 UnsupportedConfiguration、borrow 回 SnapshotIncomplete；全部 exit 1、stdout 一份完整報告、stderr 空、submitted=false、signature=null、零簽送。

## 校正註記（2026-12-26，架構設計司逐筆核對）

原始採集檔（`independent-exploration-capture.json`）原封保留，不作預期值。主任摘要中的衍生欄位有誤，架構司已校正：兩 reserve `emergencyMode` 均為 0（`K/layout.rs:105,202`）；spot 最大年齡 USDC 180 秒、cbBTC 120 秒（摘要的 256／2／0 有誤）；obligation `last_update_timestamp`（offset 28 的 u32）為 1796440665；首筆債務（offset 1296 的 u128）為 1511607529512508577549771；四個 DatedPrice 尾端 index 均為 0，必須按陣列位置讀取。`B` 同批 Clock 的 unix_timestamp 為 1798233425。草案將另建校正向量，無須重採。
