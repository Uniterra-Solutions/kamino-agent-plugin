# 專案知識庫導覽（item 310）

完整索引在專案根 [`AGENTS.md`](../AGENTS.md)：包含五層 20 crate 架構地圖、依賴方向、關鍵契約與任務狀態機入口、CLI 操作與只模擬／Scope／stale-Farm 限制、簽名邊界、驗證與 T29–T48 證據路徑，以及已知限制與文件同步狀態。每個 workspace member 的 `AGENTS.md` 內有 `manage-repo-knowledge-base` 腳本維護的 branch table 與 rendered mermaid 選路圖；根 `AGENTS.md` 不重複任何 member 的 branch table。

本檔只作最短導覽，不重複 `plans/` 全文：

| 要看什麼 | 入口 |
| --- | --- |
| 專案總覽、20 crate 索引、契約、限制、證據 | [`../AGENTS.md`](../AGENTS.md) |
| 產品需求 R1–R19、架構 §1–§15、任務 T01–T48、amendments、驗收 §1–§9 | [`../plans/20261225T1140Z-position-management/`](../plans/20261225T1140Z-position-management/README.md) |
| CLI 語法、D1–D4、`tx-output/v2`、smoke | [`../README.md`](../README.md) |
| Scope 定價與只模擬限制／T29–T39 證據 | [`position-scope.md`](position-scope.md) |
| stale 刷新與 Farm V2 同步（T40–T48） | [`position-stale-farm.md`](position-stale-farm.md) |
| 輸出遷移 v1→v2、nullable／missingReasons、退出碼 | [`position-output-migration.md`](position-output-migration.md) |
| 簽名邊界與 Signer Host 限制 | [`signing/README.md`](signing/README.md)、[`signing/signer-host.md`](signing/signer-host.md)、[`signing/limits.md`](signing/limits.md)、[`signing/key-generation.md`](signing/key-generation.md) |
| 各 crate 分支表與選路圖 | `crates/<layer>/<crate>/AGENTS.md`（全部 20 個 member） |
| 離線 fixtures／T29、T40、T37、T47 分區 | `fixtures/rpc/position-scope-mainnet/`、`fixtures/rpc/position-farm-mainnet/`、`fixtures/klend/position/scope/{cli,farm-cli}/manifest.json` |

## 知識庫現況與已知限制

- 20 個 workspace member 都有 `AGENTS.md`（合計 1,912 條保留分支列；`components/task-contract` 為無分支宣告 crate）。`vendor/` 為 excluded 快照，不建立 member 表。
- 本倉 `machine!` DSL 不在掃描器內建展開文法內（`machine_tables: 0`）；狀態機合法轉移以各 crate `src/task.rs`／`*_task.rs` 原始碼為準，表格不假造 transition rows。
- `README.md`、`docs/position-scope.md`、`docs/position-stale-farm.md` 已與 `plans/20261225T1140Z-position-management/acceptance.md` §9 T48 同步：主網**無簽模擬**成功（withdraw 1000／deposit 100 成功；`deposit 1000` → `InsufficientAmount`、`repay 1000` → `NoDebt`、`borrow 1000` → `NetValueRemainingTooSmall`；exit0 simulated／exit1 完整報告、零 signer/send/status/preview、恰一次 simulate、Farm 回讀通過），**真簽名／送出／上鏈未證**；T47 合成劇本仍標示 `synthetic: true`。
- D1 B 真送出只屬非 Scope 舊路徑的受版本審查 production constructor；所有 Scope 或 stale／Farm 受限計劃一律 `SimulationOnly`（不寫 preview、無 digest／expiresAt、舊有效確認重規劃即 `ExecutionDisabled` 零效果）；非 Scope D1 B 真送出的主網簽名／送出／上鏈仍未驗證。主網無簽模擬成功不等於真送出已驗。預設與 `--simulate-only` 對所有四個命令只模擬、不開 signer、不送出。
