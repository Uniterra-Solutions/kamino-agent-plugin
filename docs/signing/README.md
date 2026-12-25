# 簽名邊界與獨立 Signer Host

本目錄說明 `kamino-agent` CLI 的「CLI 不讀金鑰」邊界、OpenSSL 加密金鑰格式、`kamino-signer` 獨立 Signer Host 的操作方式，以及快取解鎖與零化的限制。所有文件與範例只含公開設定與占位符，**不包含任何真實私鑰、passphrase 或 keypair 檔**；測試金鑰只在測試執行時於私有暫存目錄動態產生，結束後刪除。

## 架構邊界

- **CLI Host（`kamino-agent`，`kamino-agent-host`）**：只處理公開參數、KLend 帳戶讀取、交易計劃、確認 digest、未簽訊息模擬、明示執行與報告。它只透過 Unix **sign socket** 取得公開 signer identity 與 Ed25519 簽名；不接收金鑰路徑或 passphrase，不連結 OpenSSL 或金鑰解析器，不連 control socket，也不提供 `--yes`、`--obligation-id`、`--obligation-tag`。
- **Signer Host（`kamino-signer`，`kamino-agent-host-signer`）**：獨立執行檔／行程，獨占金鑰檔、OpenSSL EVP 解密與簽名、記憶體快取解鎖、control socket 與審計。它不依賴 CLI Host、terminal 或 KLend 插件，不執行查詢、不連 Portfolio／KLend／外網，也不送交易。
- **僅 `kamino-agent-plugin-openssl-signer` 在執行期依賴 `openssl`**：OpenSSL EVP 只在 Signer Host 行程內使用。CLI 與 `kamino-agent-plugin-signer-client` 的相依樹、原始碼與 `kamino-agent` binary 符號不得出現 OpenSSL、金鑰解析器、Signer Host 或 control protocol 型別；`kamino-agent-data` 與 `signer-client` 以 `compile_fail` doctest 拒絕匯入 control 型別。
- **兩個 Unix socket 分離**，皆只在本機、0700 私密目錄內、socket 檔 0600、peer UID 必須等於 Signer Host 的有效 UID：
  - sign socket：只接受 `GetIdentity` 與 `SignMessage`；CLI 使用。
  - control socket：只接受 `Unlock`、`Lock`、`Status`；只由 `kamino-signer unlock`／`lock`／`status` 使用。
- **Provider 預留**：signer protocol 的 `provider` 欄位為 `openssl | hardware`；目前只實作 `openssl`。`hardware` 只保留 enum／協議值與固定錯誤碼 `SignerProviderUnsupported`、`HardwareSignerUnavailable`，任何 `hardware` 要求一律 fail closed，不實作硬體錢包、OS keychain 或外部簽名服務。

## 文件導覽

- [金鑰生成與 OpenSSL PKCS#8 格式](key-generation.md)：Ed25519 加密 PKCS#8 PEM 的產生、公鑰取得、權限與格式限制。
- [Signer Host 操作](signer-host.md)：`serve`／`unlock`／`lock`／`status`、socket 權限、passphrase 政策、快取生命週期與錯誤碼。
- [安全限制與驗證](limits.md)：idle timeout、零化、mlock／core dump、快取窗口風險與 OS 層驗證方式。

## 目前批准狀態（D1 B）與主網邊界

2026-12-25 董事長批准計劃全部建議（D1 B／D2 A／D3 A／D4 A）：

- **D1 B**：主網可明示 `--execute --confirm-digest <64 hex>` 真送出；**預設（無模式旗標）與 `--simulate-only` 只模擬，不簽名、不送出、不開啟 signer socket**。只模擬仍會把公開錢包地址、obligation／market／reserve 與交易意圖送給選定 RPC（預設公開主網端點 `https://api.mainnet-beta.solana.com`）。
- **D2 A**：唯一送出語法是原命令加 `--execute --confirm-digest <64 hex>`；**舊式 TTY 確認與單一 `--confirm-digest`（舊 digest）已失效**，`--yes`、混用模式、stdin 與環境授權均被拒絕。
- **D3 A**：`borrow` 允許在已有抵押的本人既有 obligation 上首次借入新 reserve（首借新 reserve）；**D4 A**：`repay` 只支援定額上限，不支援 `repay --all`。
- **Signer socket 選擇**：執行模式 `--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET`；預設／模擬模式忽略兩者且不連線。CLI 只連 sign socket 的 `GetIdentity`／`SignMessage`，不連 control socket，也不讀取金鑰、passphrase 或 keychain。
- **公開 RPC 與端點優先序**：`--rpc-url` > `KAMINO_RPC_URL` > `https://api.mainnet-beta.solana.com`；各層 trim、空白跳過、首個非空候選無效即報錯且不降級。整個流程共用同一不可變 RPC 端點；`--portfolio-url`／`KAMINO_PORTFOLIO_URL` 與 `--metrics-url`／`KAMINO_METRICS_URL` 只供 `query`／`positions` 查詢，不用於持倉管理指令。
- **確認 digest 與 TTL**：digest domain 為 `kamino-write-confirmation/v2`（canonical payload 的 SHA-256），綁定政策版本 `2`、操作、網路、錢包與預期 signer、market／obligation／reserve、mint／單位／數量、帳戶／指令 bytes、報價、風險、費用與租金上限、nonce 與時限。preview TTL 固定 **300000 ms（300 秒）**（`expiresAt = issuedAt + 300000 ms`）；滿 300 秒即過期，時鐘倒退（倒時）亦拒絕，重跑執行不重設 TTL、不換 nonce。本機紀錄位於 `position-previews/v2/<digest>.json`（目錄 0700、檔案 0600、跨程序鎖與 CAS，只有一個程序可 claim 成功）。
- **簽名後與未知結果**：執行時先重讀、重驗原 preview，再重新掃描／重建／估費租／重模擬，核對 signer identity（protocol v1、`openssl`、`mainnet-beta`、`unlocked`、Ed25519 公鑰等於 wallet）後才以 sign socket 簽一次精確 message bytes；本地嚴格驗簽、凍結並送出一次 `sendTransaction`（`skipPreflight=false`、`preflightCommitment=confirmed`、`maxRetries=0`），只可明示重送同一凍結 bytes 最多兩次，禁止重簽或換交易。結果以本地 signature 查 `getSignatureStatuses`（`searchTransactionHistory: true`）：**只有 `confirmed` 或 `finalized` 且 `err=null` 才是 `confirmed`（exit 0）；`processed` 永不當成交**。鏈上明確錯誤為 `failed`（`submitted=true`、保留 signature）；送出前明確拒絕為 `rejected`（`submitted=false`、無 signature）；逾時、矛盾、查無或耗盡為 `unknown`（`submitted=null`、保留本地 signature），必須先以同一 signature 查 `getSignatureStatuses` 再決定，不得自動重簽，也不得在未達 `confirmed`／`finalized` 且 `err=null` 前宣稱成交。完整 CLI 語法、四個命令（`deposit-collateral`／`withdraw-collateral`／`repay`／`borrow`）、`tx-output/v2` 與 `tx-preview/v1` 遷移見根目錄 [README.md](../../README.md)。
- **測試與手動 smoke**：預設測試全部離線，使用 fake signer／scripted RPC／合成 fixtures，不讀真金鑰、不連網、不碰 keychain。唯一的主網 opt-in 是手動 `KAMINO_RUN_MAINNET_SMOKE=1` 的 `#[ignore]` smoke：唯讀查詢 smoke 與未簽交易的 **`simulateTransaction` 模擬** smoke；模擬 smoke 不讀金鑰、不連 signer、不簽名、不送出、不呼叫 status，提前拒絕標示為未完成模擬，程式 `err` 標示為模擬失敗，只有真正通過才報成功；結果只作觀察，**不是 CI 或發布門檻**。
