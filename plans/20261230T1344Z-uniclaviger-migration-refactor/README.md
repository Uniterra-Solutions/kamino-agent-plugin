---
plan_id: 20261230T1344Z-uniclaviger-migration-refactor
title: uniclaviger 全面搬遷重構（依 architecture-design-methodology 粉本設計）
stage: approved
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-30T13:44:00Z
updated_at: 2026-12-30T13:51:50Z
supersedes: null
---

# uniclaviger 全面搬遷重構

董事長指示按新的 architecture methodology 就 uniclaviger 提出完整搬遷、重構意見，使其符合我們最佳實踐的粉本設計；2026-12-30 董事長批准架構原稿並指示「開始切任務實作」。

- [需求與驗收 R1–R11](requirements.md)：行為凍結（CLI／輸出／綁定查詢／倉位／橋／Signer）、方法論硬不變量、逐片清退、最後撤銷 task-contract（24→23）、文件與 skills 同步、工程閘門；驗收全部工程可判定。
- [宏觀架構方案](architecture.md)：架構設計司 2026-12-30 只讀原稿（item 478）；四元、五層變更、essential／accidental 與政策 owner、新 facts 歸屬、契約與流程邊界、替代方案／風險／不做事項、32 片搬遷與清退、方法論自檢。
- [任務切分（P01–P06 前置、I02a–I33 實作）與 R1–R11 覆蓋表](tasks.md)：軟件開發司切分、主任核對齊全（R1–R11 雙向覆蓋一致、依賴均有效）；前置工作最大並行度 6，實作工作最大並行度 1（依 architecture.md §8 順序切片）；主任核對後定稿，2026-12-30 董事長已批准開始切任務實作、據此派工。
