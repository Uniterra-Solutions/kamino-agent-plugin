---
plan_id: 20261218T1825Z-withdraw-stake-transactions
title: KLend Obligation 抵押品注入與提取交易架構
stage: draft
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-18T18:27:02Z
updated_at: 2026-12-18T18:58:00Z
supersedes: null
---

# KLend Obligation 抵押品注入與提取交易架構

董事長澄清本計劃主要目的為支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」：即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn Vault withdraw、Farms stake 或 Liquidity；「stake」按董事長澄清理解為抵押品注入。董事長已於 2026-12-18 就全部選項定案（見下）；本計劃據此更新到定稿，**不改 main、不改版本號、不實作交易功能**；未經董事長批准不開始實作。既有唯讀 CLI 的綁定、查詢、持倉核對規則（`20261217T1514Z-wallet-positions` 的 R1–R8）保持不變。

- [產品需求與候選驗收 R1–R12](requirements.md)：P0 只做 KLend obligation 抵押品注入（既有或依規則新建 Vanilla obligation）與提取（V2 綜合指令、refresh、既有 obligation 選擇規則、完整掃描才可自動建立、preview 明示新建與 rent、同交易原子完成、fail-closed：health／LTV、流動性不足、queue／cap、collateral farm staked）；搬出 Earn withdraw、Farms staking、Liquidity withdraw、KLend 單純 cToken redemption。含金額語義、捨入上限、驗收 R1–R12 及實作前待核實事項。
- [架構設計](architecture.md)：vendor/klend 與 klend-sdk 對 V1／V2 指令、帳戶順序、refresh、rounding、health／LTV、liquidity／queue／cap、farm、obligation 關閉、obligation 發現與自動建立（PDA／tag／id／seed、`initUserMetadata`／`initObligation` 帳戶與次序、rent、原子性）的證據；四元與五層；OpenSSL PKCS#8 金鑰庫、獨立 Signer Host＋Unix socket、記憶體快取解鎖生命週期（idle timeout／lock／零化／TTY/fd 入口）與「CLI 不讀金鑰」可證明性；交易流程與表驅動狀態機、重送與冪等規則、KTX 邊界、測試策略、主網只允許 opt-in 模擬。
- [工程任務 T1–T6 與 PR1–PR6](tasks.md)：contract-first T1；PR2 solana-tx＋tx-submit、PR3 signer 三件組（含快取解鎖）、PR4 KLend 發現／collateral 插件、PR5 CLI／terminal 整合、PR6 邊界審計／文件／opt-in 主網模擬 smoke；依賴、涉及 crate、獨立驗收與風險。
- [修訂紀錄](amendments.md)（append-only）：已記錄董事長 OpenSSL／CLI 不讀金鑰方向、範圍收窄為 KLend obligation 抵押品注入與提取，以及 2026-12-18 全部選項定案（獨立 Signer Host、快取解鎖、支援自動建立 obligation、withdraw collateral base units、主網只模擬、硬體 provider 預留）。

## 董事長已定案的事項（2026-12-18）

1. **Signer 形態**：獨立本地 Signer Host＋Unix domain socket（A）；CLI／Host 不連結 OpenSSL、不接觸金鑰或 passphrase、不連 control socket。
2. **Passphrase 政策**：Signer Host 記憶體快取解鎖（B）；unlock 入口為 `kamino-signer unlock` 從 TTY／繼承 fd 取得 passphrase 經 control socket 送 Signer Host，解鎖一次快取已解鎖 Ed25519 key；idle timeout（預設 300 秒）／explicit lock／SIGTERM／金鑰檔變更即零化並回 `Locked`；失敗次數限制；passphrase 不經 CLI、不落盤、不入 args／env／log／fixture。
3. **`initObligation`**：P0 支援；`deposit-collateral` 在目標 market 完整掃描證明零個 wallet-owned obligation 且未提供 `--obligation` 時，同一交易內建立 Vanilla `tag=0, id=0, seed=default` obligation（如需要先 `initUserMetadata`）再 refresh＋存入；preview 必須明示新 obligation、PDA、tag/id、UserMetadata（如需）、rent 明細與來源，經二次確認；不得默默建立；失敗整筆原子回滾。示例錢包兩個既有 obligation 各屬一個 market，走不建立新 obligation 的 existing 路徑；`withdraw-collateral` 永不建立 obligation；P0 不支援指定其他 tag／id／seed；多 obligation 須以 `--obligation` 指定。
4. **Withdraw 金額語義**：collateral cToken base units＋`--all`（A）；preview 同時顯示 expected underlying liquidity floor 與 bounds。
5. **主網真實寫入門檻**：P0 只允許手動 opt-in 主網 **模擬**（不簽名、不送出）；**不允許 P0 真主網寫入**（A）。
6. **硬體錢包**：Signer protocol 自 P0 起預留 provider 欄位（`openssl|hardware`）與錯誤碼（`SignerProviderUnsupported`／`HardwareSignerUnavailable`），只設計不實作。

## 實作前待核實（非待決策）

- 兩個示例 obligation／reserve 的原始 KLend 帳戶 bytes 尚未抓取（目前只有公開 Portfolio snapshot）；T1/T4 以公開 RPC 只讀擷取成 fixture 或合成 layout 並註明。
- 新建流程 `initUserMetadata`（`user_lookup_table=default`、不建 LUT）＋`initObligation`＋`refreshObligation`（空 remaining accounts）＋`deposit V2` 同一交易的實際模擬與 1,232-byte 大小；不能單筆容納即 fail closed，不拆交易。
- V2 optional farm placeholder 序列化待 T1 以 vendor interface／IDL fixture 核實。
- OpenSSL EVP API／版本矩陣（本機 OpenSSL 4.1.1 CLI 已實測）與 `mlock`／zeroize 平台成效；系統不支援時 fail closed。
- Rent lamports（UserMetadata 1032 bytes、Obligation 3344 bytes）與 SOL 餘額／bounds 以 scripted RPC fixture 鎖定。
