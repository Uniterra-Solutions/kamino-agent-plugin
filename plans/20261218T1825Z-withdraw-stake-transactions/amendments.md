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


## 2026-12-18T18:58:00Z — 董事長定案全部選項（plan 定稿）

來源：董事長透過董事長辦公廳主任轉達六項決定：

1. Signer 形態：獨立本地 Signer Host＋Unix socket（A）。
2. Passphrase 政策：Signer Host 記憶體快取解鎖（B）：idle timeout／lock、zeroize；TTY／fd 解鎖入口。
3. `initObligation`：P0 支援——`deposit-collateral` 在目標 market 沒有 wallet-owned obligation 時自動建立 obligation；preview 必須明示建立與 rent 並經二次確認，不得默默建立。示例錢包兩個既有 obligation 情況仍走不建立新 obligation 路徑，另加無 obligation 錢包自動建立案例。
4. Withdraw 金額輸入語義：collateral cToken base units＋`--all`（A）。
5. 主網真實寫入門檻：只允許手動 opt-in 主網模擬，不允許 P0 真主網寫入（A）。
6. 硬體錢包：P0 起預留同一 signer protocol 的 provider 欄位與錯誤碼（只設計不實作）。

影響：

- `requirements.md`／`architecture.md`／`tasks.md`／`README.md` 同步更新定稿：新增 §2.7 obligation 目標選擇與自動建立（完整 account scan 0／1／多／失敗、Vanilla tag=0/id=0/seeds default、`initUserMetadata` 如需＋`initObligation`＋refresh＋`deposit V2` 同一交易原子次序、PDA／UserMetadata、rent 1032／3344 bytes、preview／digest／報告、失敗與競態）；新增 Signer Host 記憶體快取解鎖生命週期（`Locked`／`Unlocked`、`kamino-signer serve/unlock/lock/status`、TTY／fd、idle timeout 預設 300 秒、explicit lock、SIGTERM、key 檔變更、失敗計數、EVP_PKEY 快取與 zeroize、control socket 與 sign socket 分離、provider 欄位預留）；更新 R1–R12、fail-closed 表、狀態機、報告欄位／錯誤碼、測試與 6 個 PR 內容。
- 說明：董事長原第 3 項提到「是否允許指定 id」由架構明確設計：P0 不允許指定 tag／id／seed，自動建立只支援 Vanilla tag=0、id=0、seed1=seed2=default；同一 market 多個 obligation 以 `--obligation` 選既有，不自動建立第二個；指定 id 或其他 tag 列未來 P1／另案。若董事長要 P0 支援指定 id 需另行裁決。
- stage 仍 `draft`（待董事長批准 plan）；不開始實作、不改 main、不改版本號。

## 2026-12-18T19:10:00Z — T1 實作澄清：control protocol 純資料置於 `plugins/openssl-signer`（不進 CLI-facing data）

來源：PR1（T1）實作時發現 T1 內容同時要求 `data/shared` 含 signer protocol／control protocol 純資料，以及 Done when「control protocol 型別不能從 CLI crate 匯入」。若把 control protocol 放在所有 CLI crate 都依賴的 `kamino-agent-data`，CLI crate 即可直接匯入含 passphrase 的 control 型別，與安全邊界衝突。

修訂（只影響 T1 宣告位置，不變更任何產品範圍／行為）：

- `kamino-agent-data::signer` 保留 CLI-facing signer protocol 純資料（`SignerProvider`、`SignerIdentity`、`SignMessageRequest`、`SignedMessage`、`SignerRequest`／`SignerResponse` 等），不含 control 型別或 passphrase。
- control protocol 純資料（`ControlRequest`／`ControlResponse`／zeroizing `PassphraseBytes`）改置於 `kamino-agent-plugin-openssl-signer::control`；只有 `kamino-agent-host-signer` 依賴該 crate，`host/cli`、`signer-client`、`components/write-transaction` 與其他 CLI-facing crate 不依賴它，並以 `compile_fail` doctest 證明無法從 CLI-facing data 或 signer-client 匯入。
- 其餘 T1 contract outputs、狀態機、依賴限制與驗收維持不變。

## 2026-12-18T19:20:00Z — T1 鎖定新增相依版本

來源：PR1（T1）實作。

- 根 `Cargo.toml` 新增並由 `Cargo.lock` 鎖定：`base64 0.22`（lock 0.22.1）、`ed25519-dalek 2`（lock 2.2.0）、`openssl 0.10`（lock 0.10.82，只出現在 `plugins/openssl-signer` 與 Signer Host 相依樹）、`sha2 0.10`（lock 0.10.9）、`zeroize 1.8`（lock 1.9.2）、`solana-pubkey 2.2`＋`curve25519`（lock 2.4.0）、`solana-message 2.2`（lock 2.4.0）。
- 既有 crate 只加 manifest 相依：`plugins/klend`（`base64`、`sha2`、`solana-pubkey`）、`plugins/terminal`（`serde_json`）、`host/cli`（`component-write-transaction`、`plugin-signer-client`、`plugin-solana-tx`、`plugin-tx-submit`）；不改唯讀原始碼或行為。`host/signer` 不在 `workspace.dependencies`（與既有 `kamino-agent-host` 一樣為 binary package，由 workspace member glob 納入）。
- 所有 crate 沿用 workspace version `0.1.0`；不改版本號。

## 2026-12-18T19:28:42Z — T2（PR2）實作澄清：交易編譯輸入封套與 RPC 型別

來源：PR2（T2，`plugins/solana-tx`＋`plugins/tx-submit`）實作。

修訂（不改 T1 已定案 contract 型別、不改產品範圍、不改版本號）：

- `solana-tx`：T1 `TransactionPlan` 只含可驗證 plan 資料，沒有 fresh recent blockhash、fee payer 或已解析 ALT 帳戶內容；T2 以插件本地 `CompileRequest`（`plan`＋`fee_payer`＋`recent_blockhash`＋已解析 `LookupTable` 陣列）作為編譯任務輸入封套，輸出 `CompileOutcome` 同時提供 `UnsignedMessage` 與 `MessageDigest`（SHA-256 of unsigned message bytes），不修改 `kamino-agent-data` 或 T1 task-contract 契約。`TransactionPlan` 不變。
- `solana-tx`：簽名為 Ed25519 對完整未簽 message bytes 簽名（Solana 慣例）；`MessageDigest` 為該 message bytes 的 SHA-256 供 signer protocol／報告使用；簽名組裝以確認錢包（fee payer 公鑰）本地驗簽並拒絕多重 signer、公鑰不符、fee payer 不符、無效簽名及非 1,232-byte 交易。
- `solana-tx`：1,232-byte 上限以完整序列化 signed transaction（compact-u16 簽名數＋64-byte 簽名＋message bytes）計算並在編譯與簽名組裝時 fail closed `TransactionTooLarge`；未簽 message 仍受 T1 `MAX_UNSIGNED_MESSAGE_BYTES = 1,232` 限制。
- `solana-tx`：編譯依 `InstructionKind` 驗證固定 P0 頂層程式 allowlist（`ComputeBudget`、KLend program、Associated Token program）；解碼同樣拒絕 allowlist 以外頂層程式（`UnknownProgram`），以供 KTX adapter／debug 對照前拒絕未知程式。解碼不驗簽，只解析與解壓縮 ALT；簽名驗證由組裝任務在確認 fee payer 後執行。
- `tx-submit`：T1 data 無 RPC 請求／回應型別，T2 以插件本地公開型別（`SolanaRpcTransport`、`TxSubmitConfig`、`Commitment`、per-call outcome 型別、`TxSubmitError`、`TxSubmitTask`）封裝 RPC，重用 T1 `SignedTransaction`、`UnsignedMessage`、`SimulationOutcome`、`SignatureBytes`；非 mainnet 全部方法零請求回 `UnsupportedNetwork`；送交易 session 凍結首次 `SignedTransaction` bytes，後續只接受同一 bytes 重送，不同 bytes 本地拒絕零請求。
- `tx-submit`：`simulateTransaction` 結果以 `err != null`／log 錯誤行判定失敗，並將已知 KLend／Solana 錯誤名稱（R7 所列與固定錯誤碼）映射為 `SimulationOutcome::Failed { error: WriteErrorCode }`，無法辨識者回 `SimulationFailed`；`sendTransaction` 的 duplicate／already processed、blockhash expired、preflight simulation error 與未知 JSON-RPC error 分類為 `SendOutcome` 或固定 `TxSubmitError`，不重試、不 sleep、不輪詢。
- 相依：`tx-submit` 新增 `serde_json.workspace = true`（T1 已鎖定 `serde_json 1.0`，非新 crate）；`solana-tx` 新增 dev-dependency `serde_json.workspace = true`；`Cargo.lock` 僅更新此二 package 的依賴清單，未改任何 crate 版本。fixtures 新增 `fixtures/transactions/**` 與 `fixtures/rpc/**`，全為公開金鑰／合成交易向量與 scripted RPC 回應，無私鑰或 passphrase；簽名測試金鑰於測試執行時由 `/dev/urandom` 動態產生、僅存在記憶體。
