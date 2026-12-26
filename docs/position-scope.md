# Scope 預言機定價與只模擬模式（KLend 四項持倉管理）

本文件說明 `deposit-collateral`、`withdraw-collateral`、`repay`、`borrow` 在 Scope 預言機定價下的行為、權限上限、版本限制與驗收邊界。對外命令語法、digest／TTL／簽送追蹤與預設 `tx-output/v2` 契約不變；本文件只補 Scope 相關限制與可驗證的離線重播方式。

## 支援範圍與版本限制

- 只支援本倉已公開證據核實的 **Scope 單段 spot 與單段 TWAP** 形狀：`scope-types 1.0.0`（Kamino-Finance/scope commit `2fb674083e98ced60fc4df95814358926f28ea46`），主網 feed owner／program id `HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ`，`executable=false`，帳戶長度固定 `28,712` bytes（`8 + 32 + 512 × 56`），discriminator `598076dd0648b492`，DatedPrice 讀取位置 `40 + 56 × i`。
- reserve 的 Scope 設定必須是單段 `[i, 65535, 65535, 65535]`；spot 與 TWAP 各自在合法表內且共用同一 feed。多段、空洞、全 MAX、全零、Switchboard、同一 reserve 混配來源或未支援鏈形一律拒絕；Pyth-only 路徑維持原行為。
- 只讀取所求位置 `i` 的 `value`、`exp`、`last_updated_slot`、`unix_timestamp`；不要求尾端 +54 的 u16 等於 `i`。`value`、發布時間必須為正，`exp` 保留精確值，更新 slot 不得超過 B，`exp ≤ 36`，換算採受檢整數且縮放後不得為零。
- 價格時效只使用 **同一最終批次 B 的 Clock**（`SysvarC1ock11111111111111111111111111111111`、owner `Sysvar1111111111111111111111111111111111111`、40 bytes、slot=B、Unix 秒為正）：不採用本機時間、`getBlockTime`、`getSlot`、reserve 舊價或舊旗標。先拒絕未來時間，再分別核 spot／TWAP 年齡上限（0≤age≤max）、TWAP 偏離（`abs(spot−TWAP)×10000 < spot×bps`，等於即拒）與 `block_price_usage`。
- B 批次為單一 confirmed `getMultipleAccounts`，`B ≥ F = max(callerFloor, S, 探索最高槽)`；所有帳戶 owner／executable／lamports／bytes 與 Clock 只取自 B。探索來源只是定位，不可回填 B。明選 obligation 時沒有 T；自動選倉或新建另有一次 `T ≥ B` 完整掃描覆核，`T−S ≤ 32` slots，變更或超界可同端點整輪重取一次。
- 非受檢舊路徑（非 Scope、新倉、legacy）不因 Scope 而放寬：obligation／reserve stale、Farm collateral／debt、緊急停用、缺價、obsolete、無債、額度不足、提後不健康、超額還款、交易過大等仍按原固定錯誤碼拒絕。既有倉 Scope 受檢 stale／Farm 只模擬擴充（明示 stale 刷新安全條件、V2 Farm 自動同步、UserState 已存在無 Init、目標 debt farm 拒絕、非目標 stale Scope 准入、無獨立 Farm 操作）另見 [docs/position-stale-farm.md](position-stale-farm.md)；T47 離線合成四操作重播（`synthetic: true`）不代表真實主網成功；舊 T28 錄影的四條真倉案例在舊 Scope 尚未支援時的正確結果是 `UnsupportedConfiguration`（borrow 為 `SnapshotIncomplete`），不構成成功模擬證據。
- T48 已驗收主網**無簽模擬**事實：原錢包／market／obligation／USDC 目標 `withdraw-collateral --collateral-base-units 1000` 及另存 `deposit-collateral --liquidity-base-units 100` 成功（exit0、`status=simulated`、`submitted=false`、signature／confirmationDigest／expiresAt／nextAction 全 null、warnings 含 `SimulationOnly`、零 signer/send/status、無 preview 落盤、恰一次 `simulateTransaction`、Farm 回讀通過）；其餘原案 `deposit-collateral 1000` → `InsufficientAmount`、`repay 1000` → `NoDebt`、`borrow 1000` → `NetValueRemainingTooSmall`（exit1 完整報告、零模擬／簽送／preview）。**真簽名／送出／上鏈未證**。
- **D1 B 真送出只屬非 Scope 舊路徑的受版本審查 production constructor**；所有 Scope 或 stale／Farm 受限計劃一律 `SimulationOnly`，舊有效確認重規劃出受限計劃以 `ExecutionDisabled` 拒絕零效果；主網無簽模擬成功不等於真送出已驗。
- 測試全程離線：不連網、不讀真金鑰、不碰 keychain、不簽名、不送出、不查 `getSignatureStatuses`。唯一主網入口是主任明示 `KAMINO_RUN_MAINNET_SMOKE=1` 的 ignored 手動 smoke；未設定時不執行，也不是 CI／發布門檻。

## 只模擬權限與無可用確認輸出

- 只要本倉任一存款、借款、非目標 reserve 或新建目標依賴 Scope，該輪計劃的用途上限就是 **SimulationOnly**；Host 不再提供裸 `PositionPlan` 正式入口，一律把受檢 `PlannedPosition`（含用量上限）交 `PositionTask` 單一決策。
- 預設（不帶模式旗標）與 `--simulate-only` 對 Scope 計劃：編譯、核費租、恰一次 `simulateTransaction`。成功時輸出 `tx-output/v2` 的 `status=simulated`、`submitted=false`、`signature=null`、`confirmationDigest=null`、`expiresAt=null`、`nextAction=null`、`warnings=["SimulationOnly"]`，**不寫入任何可執行 preview 記錄**（`position-previews` 目錄不出現新檔），exit 0；不開啟／連線 signer，不呼叫 `sendTransaction` 或 `getSignatureStatuses`。
- `--execute --confirm-digest <64 hex>` 即使持有舊的有效 Pyth／非 Scope 確認，只要重讀重規劃出 Scope（含只有非目標 reserve 依賴 Scope），`PositionTask` 就在 `PlanPosition` 之後立即回 `Refused`、`error=ExecutionDisabled`、`submitted=false`、無 signature／digest／expiresAt，exit 1；在 signer 身分查詢、簽名、送出、狀態查詢與 preview claim／寫入之前停止，原 preview 紀錄不變。
- 無可用確認時的輸出（`tx-output/v2`，完整文件另含 `accounts`、`action`、`amount`、`quote`、`risk`、`simulation`、`fees`、`rent`、`mint`、`market`、`obligation`、`reserve`、`wallet`、`expectedSigner`、`network`、`policyVersion`、`error`）關鍵欄位如下；未知欄位為 `null` 並由 `missingReasons` 逐欄說明：

```json
{
  "schemaVersion": "tx-output/v2",
  "command": "deposit-collateral",
  "mode": "simulate",
  "status": "simulated",
  "submitted": false,
  "signature": null,
  "confirmationDigest": null,
  "expiresAt": null,
  "nextAction": null,
  "error": null,
  "warnings": ["SimulationOnly"],
  "missingReasons": [
    {"field": "signature", "reason": "no signature in this outcome"},
    {"field": "error", "reason": "no error in this outcome"},
    {"field": "confirmationDigest", "reason": "no stored preview digest"},
    {"field": "expiresAt", "reason": "no preview expiry"},
    {"field": "nextAction", "reason": "no executable next action in this outcome"}
  ]
}
```

- 無可用確認的 `simulated` 報告不是可執行授權：不得自行補 digest／到期時間或把它當成可 `--execute` 的 preview；重新執行只會再次得到只模擬結果。無法取得交易真值（例如模擬回應缺欄、無可用確認 digest 或到期時間）時，輸出以 `null` 與 `missingReasons` 明列缺失，不猜測、不默認可簽。
- 費用／租金維持原上限：網路費 ≤ 5,000 lamports、租金 ≤ 10,000,000 lamports；既有 obligation 與 ATA 的合成案例不出現新的租金項目（`rent: []`、`totalRentLamports: "0"`）。若網路費報價缺失，輸出以 `null` 與 `missingReasons` 表示，不默認成功或可簽。
- `tx-output/v2` 的 `schemaVersion`、`status` 值域、exit code（`simulated` 0、`refused`／`simulation_failed` 1、語法錯誤 2）、`missingReasons` 與「只有 `status=confirmed` 且 `confirmed`／`finalized`、`err=null` 才能入帳」規則沿用不變。

## 離線合成重播與 T29 分層邊界

- `fixtures/klend/position/scope/cli/manifest.json`：T37 合成重播清單，明列 `synthetic: true`、四操作各 1000 單位（deposit／repay／borrow 為 `liquidity-base-units`，withdraw 為 `collateral-base-units`）、公開向量錢包 `Cv4Yf4…9zo9r`、market `7u3He…5PfF`、obligation `FWNcAv…qFNh`、reserve `D6q6…gJ59`、scope feed `3t4J…chNH`，以及早拒／模擬失敗／語法錯誤案例。
- `fixtures/rpc/position-scope-mainnet/replay/{deposit,withdraw,repay,borrow}.json`：四份**合法完整合成 RPC 劇本**（每份 21 個 exchanges，含 read 與 tx transport 分列）。它們由 T29 公開最終 GMA 帳戶 bytes 衍生，但**明確是 synthetic**，不是主網採集：清除 Farm 欄位、**四個 mint 帳戶原樣保留 T29 真實 SPL Mint base layout bytes（mint 身分取自帳戶地址，不從 bytes[0..32] 取）**、補足錢包 USDC 餘額、更新 obligation stale／price status 為合法當前狀態，repay 案例加入合成 USDC borrow slot，borrow 案例把 market 最低淨值設為協議最小值，讓 1000 單位操作合法。四份劇本跑正式 Host、真插件、隔離 replay transport：成功模擬恰一次 `simulateTransaction`、exit 0、`status=simulated`、`submitted=false`、signature／digest／expiresAt／nextAction 全 null、warnings 含 `SimulationOnly`、無 preview 落盤；`simulateTransaction` 是完整 v0 交易（1 個全零 64-byte 簽名佔位、`sigVerify=false`、`replaceRecentBlockhash=false`、`commitment=confirmed`、`minContextSlot=max(B,F,blockhashContextSlot)`、`err=null`），`getMultipleAccounts` 恰一次且 `minContextSlot=B`，`getLatestBlockhash` 下限為 B，無 `getSlot`／`getBlockTime`、無 send／status／signer 連線。早拒（費超限等）0 次 simulate、exit 1、完整報告；實際程式 `err` 模擬失敗恰 1 次 simulate、exit 1、無 preview；語法錯誤 exit 2。
- T29 原檔 `fixtures/rpc/position-scope-mainnet/{independent-exploration-capture.json,scope-types-and-feed-decode.json,expected-corrected.json,manifest.json,README.md,cli/*}` 與 T28 `fixtures/rpc/position-mainnet/` 保持原樣不改；`position_scope_capture.rs` 驗原檔 SHA-256 與內容。T29 最終 GMA 以 **Q／O／K 分層重播**測試：Q 只用原第 25 個 exchange 的 `getMultipleAccounts` 回覆驗 21 帳戶與 B／F／S；O 由同一 B 的 feed bytes 解出 index 13／456／175／462 四個 facts，逐一比對 `expected-corrected.json`；K 吃同一 B 快照，原 obligation stale=1 必須以 `ObligationStale` 拒絕，不可繞過舊 stale／Farm 檢查。獨立採集的探索順序與正式 Host 不同，因此不把它接在舊 T28 CLI 後，也不拼成成功 CLI 輸出；完整新 CLI 案例由上述四份合成劇本負責，主任 T38 另存新實機向量時再沿 T37 測試重播。
- T47 另建四份可行合成 stale／Farm 案例於 `fixtures/rpc/position-farm-mainnet/replay/{deposit,withdraw,repay,borrow}.json`（清單 `fixtures/klend/position/scope/farm-cli/manifest.json`，全部明列 `synthetic: true`）：最終 B 帳戶 bytes 原樣取自 T40 真補採 `fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json`（SHA-256 `c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6`，除明列 synthetic adjustments 外不改），但 exploration `getAccountInfo` 回應與所有 `getLatestBlockhash`／`getFeeForMessage`／`simulateTransaction` 及 post 帳戶差額均是合成離線回應，真實與合成互不冒充；T40 raw、T28、T29、T37、T38 歷史原件保留不改。四案例（原提取 1000 collateral、原目標另存 100 liquidity、合成 repay、合成 borrow）預設與 `--simulate-only` 均只模擬，早拒／模擬失敗／語法錯誤與舊確認 `ExecutionDisabled`（含非目標 Farm／stale）由 `position_scope_cli.rs` 與 `position_replay.rs` 重播檢核。詳見 [docs/position-stale-farm.md](position-stale-farm.md)。
- 手動主網 smoke（`crates/host/cli/tests/mainnet_smoke.rs`）維持兩個 `#[ignore]`，只在 `KAMINO_RUN_MAINNET_SMOKE=1` 時執行；預設 `cargo test` 不連網。正式讀取路徑已改為單批 `getMultipleAccounts` 加 B 同批 Clock，不再呼叫 `getSlot`／`getBlockTime` 或旁表 lamports；四命令真倉可能仍因 stale／Farm／餘額或其他已證原因被拒絕，任何提前拒絕都標 `status=incomplete_simulation`，不得當成成功模擬。T47 起 smoke 可明選 operation／amount，並明確檢查及輸出 simulated／exit0／submitted=false／signature/digest/expiresAt/nextAction=null／SimulationOnly／無 preview 落盤／零 signer、send、status；`cargo test` exit0 本身不是成功證據；T47 本身不執行任何真主網 RPC。
