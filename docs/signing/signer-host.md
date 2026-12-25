# Signer Host 操作（`kamino-signer`）

`kamino-signer` 是獨立執行檔（套件 `kamino-agent-host-signer`），不依賴 CLI Host。它只提供四個子命令：

- `serve`：啟動 Signer Host，建立 sign socket／control socket，初始為 `Locked`。
- `unlock`：由 `/dev/tty`（關閉 echo）或繼承的數字 fd 讀取 passphrase，經 control socket 送一次 `Unlock`。
- `lock`：經 control socket 明確鎖定並清除快取。
- `status`：經 control socket 查詢目前為 `locked` 或 `unlocked`。

## 與 CLI 持倉管理執行流程的接線（D1 B 已批准）

- 2026-12-25 董事長批准 **D1 B**：主網可明示 `--execute --confirm-digest <64 hex>` 真送出；**預設與 `--simulate-only` 只模擬，不簽名、不送出、不解析或開啟 signer socket（即使已設定 `--signer-socket` 或 `KAMINO_SIGNER_SOCKET`）**。**D2 A** 舊式 TTY 確認與單一 `--confirm-digest`（舊 digest）失效；**D3 A** 允許已有抵押的既有 obligation 首次借入新 reserve；**D4 A** 只支援定額還款，不支援 `repay --all`。
- **Socket 優先序與分離**：execute 模式以 `--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET`；路徑必須是絕對路徑、長度 ≤107、無空白／NUL。CLI 只連 sign socket（`GetIdentity`／`SignMessage`），**不連 control socket**（`Unlock`／`Lock`／`Status` 只由 `kamino-signer` 子命令使用）；sign socket 與 control socket 不得是同一路徑。
- **執行前重驗**：`kamino-agent` 先取回本機 preview 紀錄（`position-previews/v2/<digest>.json`，目錄 0700、檔 0600、跨程序鎖與 CAS）並核對原 digest、payload bytes、狀態 `Available`、未過期且未倒時（TTL 固定 300000 ms＝300 秒，`expiresAt = issuedAt + 300000 ms`，滿 300 秒即過期，重跑不重設 TTL），重新掃描與重建計劃、以新 blockhash 重估費租並**每次 execute 都重模擬**，才呼叫 sign socket。
- **身分與簽名**：`GetIdentity` 須回 protocol v1、`provider=openssl`、`network_supported` 含 `mainnet-beta`、`state=unlocked` 且 Ed25519 公鑰等於 wallet；在 CAS claim 成功後只呼叫一次 `SignMessage`，內容是最後一次模擬的精確未簽 message bytes（≤1,232 bytes，剔除占位簽名）及其 SHA-256 digest。CLI 本機嚴格驗簽並核對公鑰，再凍結 signed bytes、送出一次 `sendTransaction`（`skipPreflight=false`、`preflightCommitment=confirmed`、`maxRetries=0`），只可明示重送同一凍結 bytes 最多兩次；禁止重簽、換交易或改用其他 blockhash。
- **結果查核與隱私**：送出後以本地 signature 呼叫 `getSignatureStatuses`（`searchTransactionHistory: true`）核查，**只有 `confirmed` 或 `finalized` 且 `err=null` 才算 `confirmed`（exit 0）**；`processed` 永不當成交；鏈上明確錯誤為 `failed`（`submitted=true`）；送出前明確拒絕為 `rejected`（`submitted=false`、無 signature）；逾時、矛盾、查無或耗盡為 `unknown`（`submitted=null`、保留本地 signature），先查同一 signature 再決定，不得自動重簽。預設 RPC 是公開 mainnet 端點 `https://api.mainnet-beta.solana.com`（`--rpc-url` > `KAMINO_RPC_URL` > 預設，首個非空無效不降級），只模擬也會把公開錢包地址與交易意圖送給該 RPC；Portfolio／Metrics URL 只供查詢。完整 CLI 用法與 `tx-output/v2`／`tx-preview/v1` 遷移見根目錄 [README.md](../../README.md)。

## 啟動 Signer Host（`serve`）

```sh
kamino-signer serve \
  --socket "$HOME/.kamino-signer/sign.sock" \
  --control-socket "$HOME/.kamino-signer/control.sock" \
  --key "$HOME/.kamino-signer/key.pem" \
  --public-key <base58-public-key> \
  --idle-timeout 300
```

必要參數：`--socket`、`--control-socket`、`--key`（絕對路徑）、`--public-key`（canonical Base58 32-byte Ed25519 公鑰）。兩個 socket 路徑不得相同；路徑必須是絕對路徑、長度 ≤107、無空白／NUL。

可選參數與預設／範圍：

| 參數 | 預設 | 允許範圍／說明 |
| --- | --- | --- |
| `--idle-timeout <secs>` | `300` | `1..=86400` 秒；不允許 0 或無限停用 |
| `--provider openssl\|hardware` | `openssl` | `hardware` 為 protocol 預留，P0 立即 fail closed (`HardwareSignerUnavailable`) |
| `--openssl-path <path>` | 未設定 | 只作設定記錄與非空／無 NUL 檢查；P0 不執行任何 OpenSSL CLI 子程序，實際解密／簽名使用行程內連結的 OpenSSL EVP library |
| `--max-frame-bytes <n>` | `65536` | `128..=1048576`；用於 sign socket frame（control frame 固定上限 4096） |
| `--max-unlock-attempts <n>` | `5` | `1..=100` |
| `--cooldown-secs <n>` | `30` | `1..=3600` |
| `--socket-timeout-secs <n>` | `5` | `1..=60`；socket read/write 逾時 |

啟動流程：

1. 檢查設定、呼叫 OpenSSL capability probe（最低 OpenSSL 1.1.1 且 Ed25519 可用；不支援回 `OpenSslUnsupported`），設定 `RLIMIT_CORE=0`。
2. 確認兩個 socket 的父目錄為 owner-only 0700（不存在時以 0700 建立；已存在但為 symlink／非目錄／owner 不符／有 group/other 位元一律 `KeyPermissionRejected`）。
3. 檢查金鑰檔 metadata（不讀內容、不解密）：owner／0600／regular／非 symlink；金鑰路徑必須絕對路徑。金鑰內容直到 `unlock` 才讀取。
4. 在兩個 socket 路徑不存在時 bind，權限設為 0600，確認是 socket 且無 group/other 位元。
5. 輸出 `kamino-signer ready`，初始狀態 `Locked`。`GetIdentity` 在鎖定時仍可回傳設定公鑰、`provider=openssl`、`network_supported=[mainnet-beta]` 與 `state=locked`；`SignMessage` 回 `SignerLocked`。
6. 收到 SIGTERM／SIGINT 時先 lock（`ProcessEnd`）、flush 審計、移除兩個 socket 後以成功狀態退出。

## 解鎖、鎖定與狀態（`unlock`／`lock`／`status`）

```sh
# 互動 TTY：開啟 /dev/tty、關閉 echo、讀取一行 passphrase（不進 argv/env/file）
kamino-signer unlock --control-socket "$HOME/.kamino-signer/control.sock"

# 由呼叫者繼承的數字 fd 讀取一行 passphrase（--passphrase-fd 只是 fd 編號）
kamino-signer unlock --control-socket "$HOME/.kamino-signer/control.sock" --passphrase-fd 3

kamino-signer lock --control-socket "$HOME/.kamino-signer/control.sock"
kamino-signer status --control-socket "$HOME/.kamino-signer/control.sock"
```

- `unlock` 成功 stdout 印 `unlocked`；`lock` 印 `locked`；`status` 印 `locked` 或 `unlocked`。失敗時 stderr 只印固定錯誤碼並以非零狀態退出。
- **不接受** `--passphrase <字串>`、`--key`、環境變數或檔案路徑形式的 passphrase；未知參數以 `ContractViolation` 拒絕且不回顯輸入。
- 由 fd 讀取時，逐 byte 讀到換行或 EOF，上限 1,024 bytes，移除結尾 CR/LF；空白／超長／含 NUL 一律拒絕。
- 由 `/dev/tty` 讀取時關閉 echo、寫出 `Passphrase: ` prompt、讀取後恢復原 termios；非 macOS／Linux 或無 TTY 時 fail closed（`UnlockFailed`）。
- Unlock client 以 zeroizing buffer 保存 passphrase，經 control socket 送出後立即 zeroize；frame body 也在兩端以 `Zeroizing` 緩衝保存並清除。

## Control socket 權限與協議

- 兩個 socket 都位於 owner-only 0700 目錄，socket 檔案 0600；**不支援 TCP、不監聽網路**。
- accept 時以 OS peer credentials（macOS `getpeereid`／Linux `SO_PEERCRED`）檢查 peer UID 必須等於 Signer Host 有效 UID，否則是 `peer_rejected` 並關閉連線。
- 每個連線只處理一個長度前綴 frame（4-byte big-endian payload 長度 + 2-byte version + 1-byte kind + body）；版本目前為 1；逾時由 `--socket-timeout-secs` 控制。
- sign socket kind：`1=GetIdentity`、`2=SignMessage`；回應 kind：`1=Identity`、`2=Signed`、`3=Error`。sign socket 拒絕 control kind（`0x81` 以上），control socket 也拒絕 sign kind，兩者 namespace 分離。
- control socket kind：`0x81=Unlock`、`0x82=Lock`、`0x83=Status`；回應 kind：`0x81=Unlocked`、`0x82=Locked`、`0x83=Status`、`0x84=Error`。control frame 上限固定 4,096 bytes，control client 逾時固定 5 秒。
- `SignMessage` 只收完整未簽訊息 bytes（≤1,232 bytes）、其 SHA-256 digest、network=`mainnet-beta`、request id 與公開 context；Signer Host 驗 digest 一致、網路、長度與目前狀態，不解析 Solana 交易、不接受檔案路徑、不匯出私鑰。成功後以快取 Ed25519 key 對完整 bytes 做 one-shot raw 簽名，回 64-byte signature 與 signer 公鑰；`Unlocked` 時 `SignMessage` 若遇到金鑰檔被替換或逾時，先 lock 再回 `SignerLocked`。

## Passphrase 政策與失敗限制

- passphrase 只由 `kamino-signer unlock` 取得，經 0600 control socket 送入 Signer Host；不經 `kamino-agent` CLI、不落盤、不進 args／env／log／fixture。
- 解密成功後 Signer Host 立即 zeroize 該次 passphrase 並快取已解鎖 `EVP_PKEY`；OpenSSL 失敗只映射為固定 `WrongPassphrase` / `KeyUnreadable`，不含 OpenSSL stderr。
- 解鎖失敗累計 `failed_unlock_attempts`；達 `--max-unlock-attempts`（預設 5）後設定 `cooldown_until = now + cooldown`（預設 30 秒）。冷卻期間即使提供正確 passphrase 也直接回 `TooManyUnlockAttempts`，不做解密；冷卻結束後重新允許嘗試並重置計數。
- 已在 `Unlocked` 時再次 `Unlock` 直接回 `Unlocked`，不快取替換金鑰、不重置 idle deadline，也不提供任何解鎖旁路。
- 金鑰檔被替換或修改（dev、inode、size、mtime、ctime、mode、uid、nlink 快照改變）時立即 lock（`KeyFileChanged`），之後 `SignMessage` 回 `SignerLocked`；需重新 unlock（新金鑰仍須符合設定公鑰，否則 `SignerIdentityMismatch`）。

## 快取解鎖生命週期

狀態機只有 `Locked` 與 `Unlocked`：

| 事件 | `Locked` | `Unlocked` |
| --- | --- | --- |
| `UnlockOk` | → `Unlocked`（解密成功且公鑰等於設定值） | 保持 `Unlocked`（不替換金鑰、不重置 timer） |
| `UnlockFailed` | 保持 `Locked`（累計失敗、可能進冷卻） | 不會發生（不重解密） |
| `SignMessage` | 保持 `Locked`，回 `SignerLocked` | 保持 `Unlocked`，成功簽名才刷新 idle deadline |
| `Lock`（explicit） | 保持 `Locked` | → `Locked`（記錄 `explicit`） |
| `IdleTimeout` | 保持 `Locked` | → `Locked`（記錄 `idle_timeout`） |
| `ProcessEnd`（SIGTERM／SIGINT） | 保持 `Locked` | → `Locked`（記錄 `process_end`） |
| `KeyFileChanged` | 保持 `Locked` | → `Locked`（記錄 `key_file_changed`） |

- `Unlocked` 時記錄 `unlocked_at`、`last_successful_sign_at`、`idle_deadline = now + idle_timeout`；只有**成功簽名**（`SignMessage` 驗證通過並回簽名）重置 `last_successful_sign_at` 與 idle deadline。`GetIdentity`、`Status`、失敗請求、驗簽失敗都不延長。
- Signer Host 主迴圈以 monotonic 時鐘定期 tick（poll 最長約 100 ms 或 idle deadline 剩餘時間）；`tick` 在金鑰檔變更或 `now >= idle_deadline` 時 lock。`SignMessage` 進入時也會先 tick。
- Lock 會 drop 快取的 `EVP_PKEY`（OpenSSL 釋放私鑰記憶體）、清除 `unlocked_at`／`last_successful_sign_at`／`idle_deadline`、狀態回 `Locked`。程序結束時先 lock 再移除 socket。
- 審計事件寫到 stderr：`unlocked`、`unlock_failed`（錯誤碼）、`locked`（reason：`explicit`／`idle_timeout`／`process_end`／`key_file_changed`）、`sign_ok`／`sign_failed`（request id、digest、result）。審計不含 passphrase、私鑰或明文 key bytes。

## 固定錯誤碼（與 `WriteErrorCode` 一致）

- 簽名／可用性：`SignerUnavailable`、`SignerIdentityMismatch`、`SignerDenied`、`SignerLocked`、`SignerProviderUnsupported`、`HardwareSignerUnavailable`。
- 解鎖／金鑰：`UnlockFailed`、`TooManyUnlockAttempts`、`WrongPassphrase`、`KeyUnreadable`、`KeyPermissionRejected`、`OpenSslUnavailable`、`OpenSslUnsupported`。
- 協議／設定：`ContractViolation`、`UnsupportedNetwork`。

錯誤訊息不回顯 passphrase、私鑰 hex／base58、明文 keypair JSON、未過濾 OpenSSL stderr 或敏感輸入原文；POSIX 上無法啟動 OpenSSL／版本不支援時一律 fail closed，不退回明文金鑰或環境變數金鑰。
