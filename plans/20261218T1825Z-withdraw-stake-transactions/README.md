---
plan_id: 20261218T1825Z-withdraw-stake-transactions
title: 基本 Withdraw 與 Stake 交易架構
stage: draft
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-18T18:27:02Z
updated_at: 2026-12-18T18:30:00Z
supersedes: null
---

# 基本 Withdraw 與 Stake 交易架構

董事長要求為 `~/kamino-agent-plugin` 設計支援基本 withdraw 與 stake 交易的架構，並加入「OpenSSL 加密私鑰儲存」及「CLI 不讀取金鑰就送交易」兩項方向。本計劃只做架構設計，**不改 main、不改版本號、不實作交易功能**；未經董事長批准不開始實作。既有唯讀 CLI 的綁定、查詢、持倉核對規則（`20261217T1514Z-wallet-positions` 的 R1–R8）保持不變。

- [產品需求與候選驗收 R1–R12](requirements.md)：範圍分階段（P0 Earn Vault withdraw + 非 delegated Farm stake／unstake／withdraw-unstaked；P1 Liquidity withdraw-all 與 KLend reserve 即時 withdraw）；簽名／金鑰／確認／冪等／報告驗收；待董事長決定的範圍與安全選項。
- [架構設計](architecture.md)：官方 KTX／SDK／IDL 證據、四元與五層、**OpenSSL 加密 PKCS#8 金鑰庫與獨立 Signer Host + Unix socket 邊界**、四種 signer 形態威脅模型、交易流程與表驅動狀態機、重送與冪等規則、測試策略、主網風險與人為門檻。
- [工程任務 T1–T11 與 PR 拆分](tasks.md)：contract-first T1；signer 協議與 OpenSSL signer 分開 PR；P0／P1／P2 次序、依賴、涉及 crate、獨立驗收與風險。
- [修訂紀錄](amendments.md)（append-only）：已記錄董事長 2026-12-18 OpenSSL／CLI 不讀金鑰方向。

**待董事長決定**（詳見 `requirements.md` 與 `architecture.md` §10）：

1. 首版範圍：A 建議（P0 Earn withdraw + Farms stake/unstake/withdraw-unstaked；P1 Liquidity withdraw-all 與 KLend reserve withdraw）／B 全部首版／C 只 Earn withdraw + stake。
2. Signer 邊界形態：A 建議（獨立本地 Signer Host + Unix socket，CLI／Host 不連結 OpenSSL、不含金鑰路徑／passphrase）／B in-process 插件／C CLI 直接啟 openssl 子程序。
3. Passphrase 政策：A 建議（每次由 Signer Host TTY／fd 輸入、不快取）／B signer agent 記憶體快取解鎖（idle timeout／lock／零化）／C 外部憑證或硬體錢包。
4. 硬體錢包是否自 P0 即保留同一 signer protocol 的 provider 接口（只設計不實作）。

未證事項：KTX `/ktx/kvault/withdraw` 的 `amount` 是 shares 還是 token 數量；KTX klend withdraw 是否處理提款佇列／obligation；OpenSSL 在目標部署平台的版本矩陣。以上在實作前或 T1 核實，未證前 fail closed。
