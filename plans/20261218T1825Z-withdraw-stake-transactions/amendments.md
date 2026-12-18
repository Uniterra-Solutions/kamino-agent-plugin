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
