# 簽名邊界與獨立 Signer Host（P0）

本目錄說明 `kamino-agent` CLI 的「CLI 不讀金鑰」邊界、OpenSSL 加密金鑰格式、`kamino-signer` 獨立 Signer Host 的操作方式，以及快取解鎖與零化的限制。所有文件與範例只含公開設定與占位符，**不包含任何真實私鑰、passphrase 或 keypair 檔**；測試金鑰只在測試執行時於私有暫存目錄動態產生，結束後刪除。

## 架構邊界

- **CLI Host（`kamino-agent`，`kamino-agent-host`）**：只處理公開參數、KLend 帳戶讀取、交易計劃、確認 digest、未簽訊息模擬與報告。它只透過 Unix **sign socket** 取得公開 signer identity 與 Ed25519 簽名；不接收金鑰路徑或 passphrase，不連結 OpenSSL 或金鑰解析器，不連 control socket，也不提供 `--yes`、`--obligation-id`、`--obligation-tag`。
- **Signer Host（`kamino-signer`，`kamino-agent-host-signer`）**：獨立執行檔／行程，獨占金鑰檔、OpenSSL EVP 解密與簽名、記憶體快取解鎖、control socket 與審計。它不依賴 CLI Host、terminal 或 KLend 插件，不執行查詢、不連 Portfolio／KLend／外網，也不送交易。
- **僅 `kamino-agent-plugin-openssl-signer` 在執行期依賴 `openssl`**：OpenSSL EVP 只在 Signer Host 行程內使用。CLI 與 `kamino-agent-plugin-signer-client` 的相依樹、原始碼與 `kamino-agent` binary 符號不得出現 OpenSSL、金鑰解析器、Signer Host 或 control protocol 型別；`kamino-agent-data` 與 `signer-client` 以 `compile_fail` doctest 拒絕匯入 control 型別。
- **兩個 Unix socket 分離**，皆只在本機、0700 私密目錄內、socket 檔 0600、peer UID 必須等於 Signer Host 的有效 UID：
  - sign socket：只接受 `GetIdentity` 與 `SignMessage`；CLI 使用。
  - control socket：只接受 `Unlock`、`Lock`、`Status`；只由 `kamino-signer unlock`／`lock`／`status` 使用。
- **Provider 預留**：signer protocol 的 `provider` 欄位為 `openssl | hardware`；P0 只實作 `openssl`。`hardware` 只保留 enum／協議值與固定錯誤碼 `SignerProviderUnsupported`、`HardwareSignerUnavailable`，任何 `hardware` 要求一律 fail closed，不實作硬體錢包、OS keychain 或外部簽名服務。

## 文件導覽

- [金鑰生成與 OpenSSL PKCS#8 格式](key-generation.md)：Ed25519 加密 PKCS#8 PEM 的產生、公鑰取得、權限與格式限制。
- [Signer Host 操作](signer-host.md)：`serve`／`unlock`／`lock`／`status`、socket 權限、passphrase 政策、快取生命週期與錯誤碼。
- [安全限制與驗證](limits.md)：idle timeout、零化、mlock／core dump、快取窗口風險與 OS 層驗證方式。

## 主網與 P0 邊界

- P0 **不提供真實主網寫入流程或測試**。CLI 的寫入命令需要先有本地 Signer Host；預設測試全部離線，使用 fake signer／scripted RPC／合成 fixtures，不讀真金鑰、不連網、不碰 keychain。
- 唯一的主網 opt-in 是手動模擬 smoke（`KAMINO_RUN_MAINNET_SMOKE=1`）：它只建立未簽交易並呼叫 `simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`），不讀金鑰、不簽名、不送出，結果只作觀察，不是發布門檻。
- 任何未證實的鏈上結果都不標 `confirmed`；Signer Host 只簽精確的未簽訊息 bytes，不解析 Solana 交易、不簽任意檔案或任意 hash、不匯出私鑰。
