# 20261218T1825Z-withdraw-stake-transactions 修訂紀錄

本檔只追加，不覆寫既有條目。每條註明生效時間、來源、修訂對象及影響。任何範圍、安全邊界或確認政策的變更，先在此追加，再更新相應文件。

## 2026-12-18T18:27:00Z — 加入董事長 OpenSSL 加密私鑰與 CLI 不讀金鑰方向

來源：董事長透過董事長辦公廳主任轉達：

> 董事長對 withdraw/stake 交易的架構新增方向：1) 可以寫一個 OpenSSL 插件，讓私鑰通過 OpenSSL 加密儲存；2) 讓 CLI 可以不讀取金鑰就送交易。請把這兩點納入正做的 plan 架構設計，評估並在 plan 中寫清楚：金鑰庫格式與 OpenSSL 用法；簽名邊界（in-process crate、獨立本地 process/Unix socket、openssl CLI 子程序）各自威脅模型、權限與可驗收方式，令「CLI 不讀金鑰」可測試、可證明；列出 passphrase 每次輸入 vs 本地 agent 快取、硬體錢包等由董事長決定的選項，不要自行定調；不得把私鑰或 passphrase 放入 version control、local binding store、CLI args/env log 或測試 fixture。

影響（本計劃初始草案即納入，尚無先前批准版本）：

- `requirements.md`：新增 R2（簽名者分離與秘密保護）、R3（preview／確認綁定）、R7（signer 只簽精確訊息）、R10（預設離線、測試金鑰執行時產生、主網只 opt-in 模擬）、R12（報告不洩漏）；新增待董事長決定的 signer 部署、passphrase 政策、硬體錢包選項。
- `architecture.md`：新增 §5 簽名與金鑰安全邊界（PKCS#8 加密 PEM、OpenSSL 實測、passphrase／權限／零化／failure handling、四種 signer 邊界威脅模型與可驗收方式、Unix socket 協議與 CLI 不讀金鑰的證明）；§4 五層改為 CLI Host 與獨立 Signer Host 兩個 actor、新增 `signer-client`／`openssl-signer`／`host/signer`；§6 交易流程加入 `GetIdentity`／`SignMessage`；§8 測試加入 signer 邊界與秘密衛生；§10 加入待決問題。
- `tasks.md`：T3／T4 拆為 signer protocol client 與 OpenSSL signer + Signer Host；PR1–PR11 更新依賴與驗收；所有測試金鑰與 passphrase 只可在測試執行時於暫存目錄動態產生，不進版本庫或 fixture。

## 2026-12-18T18:30:00Z — 草案建立（尚無先前修訂）

本計劃由 `draft` 開始，承接 `20261217T1514Z-wallet-positions` 的唯讀設計與 `20261218T1359Z-live-rpc-portfolio` 的真實來源設計；尚未經董事長批准，未開始任何寫入交易實作，不改 main、不改版本號。

## 2026-12-18T18:45:00Z — 董事長澄清：範圍收窄為 KLend obligation 抵押品注入與提取

來源：董事長透過董事長辦公廳主任澄清：

> 支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」——即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn vault withdraw、Farms stake 或 Liquidity。「stake」按董事長澄清理解為抵押品注入，不是 Farms staking。

修訂（取代本計劃先前草案的產品範圍）：

- P0 只保留兩個 KLend lending obligation 操作：`deposit-collateral`（`depositReserveLiquidityAndObligationCollateralV2` 及 `refreshReserve`／`refreshObligation`／`ComputeBudget`／可選 ATA）與 `withdraw-collateral`（`withdrawObligationCollateralAndRedeemReserveCollateralV2` 及同類前置）；支援任何已綁定錢包及既有 wallet-owned obligation（範例：錢包 `Cv4Yf4…9zo9r` 的兩個 obligation／market）。
- P0 只接受既有 obligation，**不支援 `initObligation`**（列待董事長決定／P1）；不處理 KLend 提款佇列入隊、borrow／repay、leverage、farm collateral；`deposit` 輸入 SPL liquidity base units（requested → protocol minted collateral floor → actual deposited liquidity ceil ≤ requested）；`withdraw` 預設輸入 collateral cToken base units（或 `--all` 取 deposited amount），preview 同時顯示 expected liquidity floor 與 bounds；是否支援以 liquidity token base units 指定提款列待董事長決定。
- 由 P0 移出：Earn Vault withdraw、Farms stake／unstake／withdraw-unstaked、Liquidity withdraw-all、KLend reserve 單純 cToken redemption。KTX klend deposit／withdraw 因缺少 obligation 參數，P0 不用於建構交易，也不簽 opaque base64；只保留解碼驗證 adapter 評估。
- 保留董事長 OpenSSL 方向與全部安全邊界：PKCS#8 v1 加密 PEM Ed25519、OpenSSL 解密／`pkeyutl -sign -rawin`、passphrase 只由 Signer Host 取得、獨立本地 Signer Host + Unix socket（建議基線；待董事長選 signer 形態／passphrase 政策／硬體錢包預留）、CLI／Host 不連結 OpenSSL、不讀金鑰、可證明邊界、preview＋不可變意圖＋二次確認（無 `--yes`）、必先 simulate、簽名後只重送同一 bytes／不自動重簽、金鑰與 passphrase 不入 args／env／log／磁碟／版本庫／fixture。
- `requirements.md`、`architecture.md`、`tasks.md` 已按新範圍重寫；PR 拆分縮減為 PR1（contract／狀態機／骨架）、PR2（solana-tx＋tx-submit）、PR3（signer-client＋openssl-signer＋Signer Host）、PR4（KLend collateral 插件）、PR5（CLI／terminal 整合）、PR6（邊界審計／文件／opt-in 主網模擬）。stage 維持 `draft`；未開始實作、不改 main、不改版本號。
