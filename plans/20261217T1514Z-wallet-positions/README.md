---
plan_id: 20261217T1514Z-wallet-positions
title: CLI 錢包地址綁定與 Kamino 借貸持倉查詢
stage: approved
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-17T15:14:04Z
updated_at: 2026-12-18T15:30:46Z
supersedes: null
---

# CLI 錢包地址綁定與 Kamino 借貸持倉查詢

董事長於 2026-12-17 批准本架構方案。每份本機設定在每個網路保留一個預設公開地址，換綁前須確認。CLI 查詢涵蓋 Kamino Portfolio → Positions 的全部持倉與適用欄位，並保留逐帳戶的存借明細、資料時點及完整性提示。本輪僅交付唯讀 CLI，不含 Agent Skill 與交易操作。

- [產品需求與驗收案例](requirements.md) 保留原始草案及 R1–R8。原稿的地址數量、直接持倉限制與暫緩美元估值條款，依[架構設計](architecture.md)第 1 節的董事長裁決更新。持倉頁適用的美元估值、收益及損益均納入。
- [工程任務與驗收對照](tasks.md) 涵蓋 R1–R8 及追加裁決 P。T1 完成並驗證共同契約後，T2–T8 可並行，T9 負責組裝與聯合驗收。第二輪 T10–T16 對應 2026-12-18 主網實測缺口與 PR1–PR7 拆分，見同檔下半部。
- [修訂紀錄](amendments.md)（append-only）記錄 2026-12-18 實測缺口後的口徑修訂 A1–A5（存款換算時點、Portfolio 真實端點與 wire shape、預設主網端點、Metrics 真端點與標準查詢計劃、欄位驗證狀態與 contract fixture）。

批准範圍為架構方案。Borrowing、Liquidity 的完整表頭、特殊產品歸組和收益計算期間仍須核實，驗收時須列明未證項目。
