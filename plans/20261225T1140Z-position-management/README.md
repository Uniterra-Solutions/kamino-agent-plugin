---
plan_id: 20261225T1140Z-position-management
title: KLend 持倉管理操作（collateral deposit/withdraw、repay/borrow）與預設模擬
stage: approved
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-25T11:40:00Z
updated_at: 2026-12-26T13:44:10Z
supersedes: null
---

# KLend 持倉管理操作（collateral deposit/withdraw、repay/borrow）與預設模擬

董事長要求為 `kamino-agent-plugin` 新增基本持倉管理操作（抵押品存入／取出、債務償還／額外借貸），含 simulate-only 模式、交易預設模擬、預設公開 RPC，任務拆小並逐步實作 CLI，由主任完成測試。

- [產品需求與驗收 R1–R16](requirements.md)：沿用 `deposit-collateral`、`withdraw-collateral`；新增 `repay`、`borrow`；模式與 RPC 契約；待決 D1–D4（主任按建議暫定，董事長批准時定案）。
- [架構設計](architecture.md)：現況矛盾（P0 禁送與實際可送路徑）、五層契約、KLend repay/borrow 指令與精算證據、預設模擬與 --execute --confirm-digest 跨程序重驗、簽送追蹤、tx-output/v2 遷移、fail-closed 清單與 R↔T↔檔案對照。
- [工程任務 T01–T20 與逐步 CLI 驗收 C0–C4](tasks.md)：契約先行 T01–T05，T06–T16 並行，T17 五個 commit 逐步開放 deposit/withdraw/repay/borrow 模擬，T18 確認簽送，T19 文件，T20 主任獨立驗收。
- [Scope 定價與只模擬增補（architecture §9–§14）](architecture.md)：新增 Scope plugin 解碼 task machine、真正單批讀取、Scope 全倉只模擬限制；公開主網唯讀採集證據與校正向量；R1–R16 沿用，stale/Farm 舊檢查不刪。
- [工程任務 T29–T38](tasks.md)：T29 證據、T30 契約、T31 Q 批次、T32 Scope 新 plugin 解碼 task machine、T33 K 價格、T34 C/U 只模擬報告、T35 H 接線、T36 K 全倉刷新四操作、T37 離線重播、T38 主任驗收。
- [工程任務 T29–T39](tasks.md)：Scope 新 plugin 解碼 task machine、真單批讀取、只模擬、真實 SPL Mint layout 修正；主任已於 acceptance §8 完成 T38 驗收（離線全綠、可發布 fail-closed、真主網成功模擬未證）。
- [stale/Farm 增補（R17–R19、architecture §15、tasks T40–T48）](tasks.md)：董事長批准擴充既有倉 Scope 只模擬：刷新明示 stale obligation 及單段 Scope reserves、既有已委派抵押 Farm V2 同步、首版不做 Init/debt farm；主網門檻原提取 1000 或另存 100（小額）成功才解鎖知識庫。
- [T48 主任驗收（acceptance §9）](acceptance.md)：R1–R19 全部通過；主網無簽模擬成功：原 withdraw-collateral 1000 collateral 及另存 deposit-collateral 100 liquidity；其餘原案 InsufficientAmount／NoDebt／NetValueRemainingTooSmall；真簽送未證；item 310 知識庫解鎖。
- [修訂紀錄](amendments.md)：append-only。
