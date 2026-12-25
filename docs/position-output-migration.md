# 持倉管理輸出遷移：`tx-preview/v1`／`tx-output/v1` → `tx-output/v2`

本文件說明四個 v2 持倉管理命令（`deposit-collateral`、`withdraw-collateral`、`repay`、`borrow`）的輸出遷移。`tx-output/v2` 尚未對外發布，因此不另發新版本：T21 已直接把 v2 schema 更新為支援早拒（early refusal）的 nullable 欄位與條件式 `missingReasons`，本文件、fixture 與測試同步對齊同一份 v2。唯讀 query／binding 的 `cli-output/v1` 完全不變；舊 collateral 寫入的 `tx-preview/v1` 與 `tx-output/v1` 也不再是新流程的輸出。

## 單一來源與兩份文件

- 每次命令只有一個已封存的 `PositionReport`，text 與 JSON 都由同一個 report 產生；`schemaVersion` 固定為 `tx-output/v2`。
- JSON 必有且僅有 schema 宣告的欄位：`schemaVersion`、`policyVersion`、`command`、`mode`、`status`、`submitted`、`signature`、`network`、`wallet`、`expectedSigner`、`market`、`obligation`、`action`、`reserve`、`mint`、`amount`、`accounts`、`quote`、`fees`、`rent`、`totalRentLamports`、`risk`、`simulation`、`warnings`、`confirmationDigest`、`expiresAt`、`error`、`nextAction`、`missingReasons`。不得有額外欄位或第二份提示文件。
- 金額、上下界、費用、租金、slot、時戳、比率與大整數一律是精確十進位字串；只有 schema 明列的計數與 `policyVersion` 是整數。

## 早拒（early refusal）與 nullable 欄位

未解 wallet 或尚未讀到 mint／計畫前的政策、讀取、規劃、編譯與模擬前費租失敗，必須能在沒有 wallet/mint 的情況下封成一份 `status=refused` 的完整報告：

- `wallet`、`expectedSigner`、`market`、`obligation`、`action`、`reserve`、`mint`、`amount` 可為 `null`；`accounts` 可為空陣列，`rent` 可為空陣列，`quote`、`fees`、`risk`、`simulation`、`signature`、`confirmationDigest`、`expiresAt` 可為 `null`。
- 每一個 null 欄位或空陣列都在 `missingReasons` 有且只有一筆 `{ "field": "<欄名>", "reason": "<固定原因>" }`；欄名用 JSON camelCase（例如 `expectedSigner`、`confirmationDigest`）。不得重複、缺漏、多出或未知欄位，且原因不得為空。
- 早拒不帶計畫資料：`accounts=[]`、`quote/fees/risk/simulation=null`、`submitted=false`、`signature/confirmationDigest/expiresAt=null`。
- 非 refused 的報告（`simulated`、`confirmed`、`simulation_failed`、`needs_preview`、`failed`、`rejected`、`unknown`）仍必須有完整計畫識別：`wallet`、`expectedSigner`、`market`、`action`、`reserve`、`mint`、`amount` 不得為 null；成功報告（`simulated`、`confirmed`）的 `accounts` 不得為空。
- text 投影對同一 null 欄位顯示 `null (<missingReasons 原因>)`，與 JSON 同源；不會輸出偽造的零地址或零金額。

## 狀態、送達與退出碼

| `status` | exit code | `submitted` | `signature` | 說明 |
|---|---|---|---|---|
| `simulated` | 0 | `false` | `null` | 模擬成功；無簽名、無送出；有 `confirmationDigest` 與 `expiresAt` 才能執行。 |
| `confirmed` | 0 | `true` | base58 | 鏈上 confirmed／finalized 且 `err=null`；唯一可入帳狀態。 |
| `refused` | 1 | `false` | `null` | 政策、輸入、讀取、規劃、編譯、費租或早拒；無簽名、無送出。 |
| `simulation_failed` | 1 | `false` | `null` | 實際 `simulateTransaction` 失敗或證據不足。 |
| `needs_preview` | 1 | `false` | `null` | preview 缺失、損壞、過期、已用或與原預覽不符。 |
| `rejected` | 1 | `false` | `null` | 拒簽或確定拒送；仍無簽名送達。 |
| `failed` | 1 | `true` | base58 | 已廣播且鏈上失敗；保留 signature 供查核。 |
| `unknown` | 1 | `null` | base58 | 可能已送達但結果不明；保留本地 signature，禁止重簽，先查 `getSignatureStatuses`。 |

語法錯誤只寫 stderr 並 exit 2，不產生 `tx-output/v2` 文件。`error` 是固定錯誤碼，`nextAction` 是固定可行動提示；不得回顯 RPC 原文、URL、憑證、金鑰、passphrase、socket 路徑或完整簽名交易。投影前會掃描敏感字串，偵測到即拒絕整份輸出（不輸出任何文件、不洩漏被攔內容）。

## 已封報後的交付失敗

正常流程只有 `Terminal(PositionReport) → ProjectReport → WritingOutput → Reported`。業務失敗仍是 `status=refused`／`simulation_failed`／`needs_preview`／`rejected`／`failed`／`unknown` 的已封報告，stdout 恰一份、exit 1。

只有報告已封存後，投影被敏感掃描攔下或輸出寫入失敗（含寫入前失敗與部分寫入）才是 `OutputFailed`：

- 保留原 `PositionReport` 與其中的送達證據（`submitted`、`signature`、`confirmationDigest` 等），不得改寫或降級成未送。
- 不重試或補寫第二份 stdout 文件，不重寫已部分寫出的 stdout。
- 只在獨立診斷通道（stderr）盡力寫一次固定安全訊息；stderr 本身失敗可注入且不得改變已保留的 report／送達證據，也不得把被攔資料或部分輸出回顯到診斷通道。
- 投影被攔時不得呼叫 stdout 寫入；寫入失敗時 `rendered` 最多只有一份嘗試。

## 舊腳本遷移步驟

1. 刪除 TTY 互動確認與單一 `--confirm-digest <hex>` 流程；舊 v1 digest 一律拒用，必須重新產生 v2 preview。
2. 先把舊腳本改為以原參數執行一次，讀取 `tx-output/v2`；確認 `status=simulated`、`command`、`amount`、`quote`、`fees`、`risk`、`warnings` 與仍有效的 `confirmationDigest`／`expiresAt`（TTL 300000 ms）。
3. 持有人明示後，以完全相同參數加上 `--execute --confirm-digest <64 hex>` 重跑；只有 `status=confirmed` 才可入帳。
4. `unknown` 先以報告中的 `signature` 查 `getSignatureStatuses`（含 `searchTransactionHistory`）再決定，禁止自動重簽。`failed` 保留 signature；`rejected`、`refused`、`simulation_failed`、`needs_preview` 均為未送出。
5. 解析輸出的程式必須接受早拒報告的 nullable 識別欄位，並逐欄讀取唯一 `missingReasons`；不得再把 `wallet`／`mint` 當成必然字串，也不得由錯誤文字反推錯誤碼（`error` 已是固定碼）。唯讀 query／binding 仍讀 `cli-output/v1`，無需遷移。
