---
plan_id: 20261218T1359Z-live-rpc-portfolio
title: 真實 RPC 與 Portfolio API 讀取來源
stage: approved
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-18T13:59:00Z
updated_at: 2026-12-18T13:59:00Z
supersedes: null
---

# 真實 RPC 與 Portfolio API 讀取來源

董事長於 2026-12-18 批准本設計並裁定七項：RPC 與 Portfolio API 都接真實來源；KLend 以標準 `getProgramAccounts`＋owner memcmp 過濾且要求供應商保證過濾後完整回傳；空結果即沒有持倉；拆出通用 RPC 插件；逾時、重試、退避由 Host 承擔且在業務狀態機之外；只支援 mainnet，其他網路回報不支援，絕不默換主網；允許新增 HTTP 依賴，測試全程離線。

延續 [20261217T1514Z-wallet-positions](../20261217T1514Z-wallet-positions/README.md) 的 R1–R8 與 P 判準；本計畫不改動組件業務規則，只把離線來源換成真實來源。

- [設計摘要與裁決依據](architecture.md)
- [需求與界線](requirements.md)
- [工程任務 T1–T5](tasks.md)
