---
plan_id: 20261218T1825Z-withdraw-stake-transactions
title: KLend Obligation 抵押品注入與提取交易架構
stage: draft
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-18T18:27:02Z
updated_at: 2026-12-18T18:45:00Z
supersedes: null
---

# KLend Obligation 抵押品注入與提取交易架構

董事長澄清本計劃主要目的為支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」：即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn Vault withdraw、Farms stake 或 Liquidity；「stake」按董事長澄清理解為抵押品注入。另保留董事長方向：OpenSSL 加密私鑰儲存，以及 CLI 不讀取金鑰就送交易。本計劃只做架構設計，**不改 main、不改版本號、不實作交易功能**；未經董事長批准不開始實作。既有唯讀 CLI 的綁定、查詢、持倉核對規則（`20261217T1514Z-wallet-positions` 的 R1–R8）保持不變。

- [產品需求與候選驗收 R1–R12](requirements.md)：P0 只做 KLend obligation 抵押品注入與提取（V2 綜合指令、refresh、既有 obligation、fail-closed：health／LTV、流動性不足、queue／cap、collateral farm staked、無自動 initObligation／入隊／unstake）；搬出 Earn withdraw、Farms staking、Liquidity withdraw、KLend 單純 cToken redemption。含金額語義、捨入上限、驗收 R1–R12、待董事長決定的選項。
- [架構設計](architecture.md)：vendor/klend 與 klend-sdk 對 V1／V2 指令、帳戶順序、refresh、rounding、health／LTV、liquidity／queue／cap、farm、obligation 關閉的證據；四元與五層；OpenSSL PKCS#8 金鑰庫與獨立 Signer Host + Unix socket 邊界、四種 signer 形態威脅模型與「CLI 不讀金鑰」可證明性；交易流程與表驅動狀態機、重送與冪等規則、KTX 邊界、測試策略、主網風險與人為門檻。
- [工程任務 T1–T6 與 PR1–PR6](tasks.md)：contract-first T1；PR2 solana-tx＋tx-submit、PR3 signer 三件組、PR4 KLend collateral 插件、PR5 CLI／terminal 整合、PR6 邊界審計／文件／opt-in 主網模擬 smoke；依賴、涉及 crate、獨立驗收與風險。
- [修訂紀錄](amendments.md)（append-only）：已記錄董事長 OpenSSL／CLI 不讀金鑰方向，以及 2026-12-18 範圍收窄為 KLend obligation 抵押品注入與提取。

**待董事長決定**（詳見 `requirements.md` 與 `architecture.md` §10）：

1. Signer 邊界形態：A 建議（獨立本地 Signer Host + Unix socket，CLI／Host 不連結 OpenSSL、不含金鑰路徑／passphrase）／B in-process 插件／C CLI 直接啟 openssl 子程序。
2. Passphrase 政策：A 建議（每次由 Signer Host TTY／fd 輸入、不快取）／B signer agent 記憶體快取解鎖（idle timeout／lock／零化）／C 外部憑證或硬體錢包。
3. 硬體錢包是否自 P0 起保留同一 signer protocol 的 provider 接口（只設計不實作）。
4. 是否支援 `initObligation`（建議 P0 不做，P1 另案評估；P0 只接受既有 wallet-owned obligation）。
5. 提款輸入語義：A 建議（protocol-native collateral cToken base units，另有 `--all`；preview 同時顯示 expected liquidity floor 與 bounds）／B 支援以 underlying liquidity token base units 指定，需定義 conversion／rounding 方向與 bounds。
6. 主網真實寫入門檻：是否只允許手動 opt-in 主網模擬（不簽名、不送出），或 P0 後段允許使用者手動小額真主網驗證（非 CI、非發布門檻）。

未證事項：現有兩個 obligation 的原始 KLend 帳戶資料尚未抓取（只有公開 Portfolio snapshot）；V2 optional farm placeholder 序列化待 T1 以 fixture 核實；KTX klend deposit／withdraw 缺少 obligation 參數，P0 不使用 KTX 建構交易；OpenSSL 目標平台版本矩陣尚待 T1 探測（目前只在 macOS OpenSSL 4.1.1 實測）。
