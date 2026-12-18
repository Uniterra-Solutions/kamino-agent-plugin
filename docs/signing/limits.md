# 安全限制、零化與驗證方式

## 已實作的保護

- **行程分離**：CLI（`kamino-agent`）與 Signer Host（`kamino-signer`）是兩個獨立執行檔／行程。CLI 相依樹、原始碼與 binary 符號不含 OpenSSL、金鑰解析器、Signer Host 或 control protocol；CLI 只連 sign socket。
- **金鑰檔權限**：金鑰檔必須 regular file（非 symlink）、owner 為 Signer Host 有效 UID、mode 0600；父目錄必須 owner-only 0700 且非 symlink；開啟時使用 `O_NOFOLLOW` 並再次驗證 metadata；上限 64 KiB。
- **socket 權限**：socket 父目錄 0700、socket 檔 0600、peer UID 檢查；只支援本機 Unix domain socket，不監聽 TCP。
- **passphrase 零化**：`PassphraseBytes` 不實作序列化、Debug／Display 固定 redacted、明確 lock／drop 時以 `zeroize` 覆寫；unlock client 與 Signer Host control frame body 也以 zeroizing buffer 保存並立即清除。passphrase 不寫入磁碟、env、argv、日誌或報告。
- **unlock 解密後立即清除 passphrase**：`unlock_key` 無論成功或失敗都在回傳前 zeroize passphrase buffer。
- **快取鎖定**：explicit lock、idle timeout（預設 300 秒）、SIGTERM／SIGINT、金鑰檔替換／修改都會 drop 快取 `EVP_PKEY`（OpenSSL 釋放）並回 `Locked`；鎖定後 `SignMessage` 回 `SignerLocked`。
- **失敗限制**：解鎖失敗計數與冷卻（預設 5 次後 30 秒）限制暴力嘗試；冷卻期間不做解密。
- **core dump**：Signer Host 啟動時將 `RLIMIT_CORE` soft/hard 設為 0（設定失敗即 fail closed `SignerUnavailable`），避免 core dump 捕捉已解鎖金鑰。
- **mlock（盡力）**：`PassphraseBytes` 嘗試對 passphrase 緩衝呼叫 `mlock`，失敗時仍保留 zeroizing 緩衝並在其他條件 fail closed；這只是盡力而為，不保證鎖頁成功。
- **不自動重試**：Signer Host 不自動重試解鎖、不重送簽名、不連外網、不解析交易、不匯出私鑰；CLI 簽名後只重送同一份已簽 bytes，不重簽。
- **硬體 provider 預留**：protocol 的 `provider=hardware` 與錯誤碼已保留，P0 不實作，任何 hardware 要求 fail closed。

## 已知限制（P0 不保證）

- **解鎖窗口的記憶體暴露**：`Unlocked` 期間已解鎖 `EVP_PKEY` 位於 Signer Host 行程記憶體（由 OpenSSL 管理，P0 未額外對其呼叫 `mlock`）。同 UID 的惡意程式若能 ptrace／讀取行程記憶體或 `/proc/<pid>/mem`，在窗口內仍可能取得金鑰；idle timeout、explicit lock 與 core dump 關閉只能縮短暴露時間，不等同於每次簽名重輸 passphrase 或硬體錢包。
- **passphrase 短暫經過記憶體與 socket**：unlock client 行程與 Signer Host control frame 在送出／解密前短暫持有 passphrase；同 UID 程序在該瞬間仍可能觀察到記憶體或 socket 內部緩衝。control socket 是 0600 + peer UID 檢查，但仍屬同一 UID 信任域。
- **control socket 由同 UID 可達**：同一 UID 的程式可以對 control socket 送出 `Lock`／`Status`，也能在已解鎖期間送出 `SignMessage`（仍需符合 protocol 的訊息長度、digest、network；簽名仍需經 CLI 流程與確認 digest 政策，但 Signer Host 本身不驗證 CLI 端確認 UI）。
- **swap／hibernation／備份**：P0 無法禁止 OS swap、休眠寫入磁碟或使用者備份加密金鑰檔。請使用全碟加密、關閉不安全備份，並以強 passphrase 保護 PKCS#8 PEM。
- **OpenSSL 依賴**：Signer Host 連結系統／建置環境的 OpenSSL；版本低於 1.1.1 或缺少 Ed25519 能力時啟動即 fail closed。實測參考為本機 OpenSSL 4.1.1；其他平台版本矩陣需在目標環境確認。
- **加密參數不強制**：P0 不強制 PBKDF2 iteration 下限或僅允許特定 KDF；請依 [key-generation.md](key-generation.md) 使用現代 PBES2（AES-256-CBC／scrypt）與強 passphrase，避免 legacy 參數。
- **無硬體錢包／keychain 整合**：不存取 macOS Keychain、Linux Secret Service、TPM、Ledger 等；不提供明文 keypair 匯入或 `kamino-signer init`。
- **P0 無真主網寫入**：主網只允許手動 opt-in 的未簽交易模擬 smoke（`simulateTransaction`；不簽名、不送出）；真實主網寫入流程與測試不在 P0，未來須另行批准。

## 可選的 OS 層行程隔離驗證

預設測試不執行系統呼叫追蹤（避免平台工具差異與權限要求）；需要額外證據時可手動使用：

- **Linux `strace`**：觀察 `kamino-agent` 開啟的檔案與 socket，斷言沒有開啟金鑰檔／signer 設定檔，只有 connect sign socket（不 connect control socket）。例如：
  `strace -f -e trace=openat,connect -o agent.trace kamino-agent ...`
- **macOS `fs_usage`**：以 `sudo fs_usage -w -f filesys kamino-agent` 觀察檔案開啟；或使用 `dtruss` / Instruments 檢視網路與檔案行為。
- **獨立 OS 使用者**：讓 Signer Host 以另一個 OS 使用者執行，金鑰目錄 0700 屬於該使用者；CLI 以一般使用者執行，僅能存取 sign socket（目錄與 socket 權限允許的路徑）。若需要更強隔離，這是文件建議的部署方式；P0 預設以同一使用者執行。

## 基準驗收掃描

`crates/host/cli/tests/signer_boundary_audit.rs` 與 `write_boundaries.rs` 在預設 `cargo test` 中離線驗證：

1. `cargo tree -p kamino-agent-host` 與 `-p kamino-agent-plugin-signer-client` 不含 OpenSSL、金鑰解析器、Signer Host 或 control client；只有 `plugins/openssl-signer` 執行期依賴 OpenSSL，`host/signer` 只在 dev-dependencies 使用 OpenSSL 動態產生測試金鑰。
2. `kamino-agent` binary 符號／字串不含 OpenSSL 金鑰解析、control protocol 或 Signer Host 符號。
3. CLI-facing crates 原始碼（data、components、signer-client、terminal、solana-tx、tx-submit、klend、host/cli）沒有 passphrase、私鑰、金鑰路徑、金鑰解析或 control protocol 型別；`compile_fail` doctest 拒絕匯入 control 型別與內部模組。
4. repo 追蹤檔案沒有 `.pem`／`.key`／keypair／`id.json`／passphrase 命名、沒有完整 PEM 私鑰 block、沒有 Solana keypair／secret JSON 形狀。
