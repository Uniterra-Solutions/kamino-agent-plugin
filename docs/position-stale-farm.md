# stale 刷新與 KLend V2 Farm 自動同步（只模擬擴充）

本文件說明 T40–T48 增補的 stale／Farm 支援範圍、安全條件、離線驗收邊界與手動主網 smoke。對外四個命令語法、`tx-output/v2` 契約與非 Scope 路徑不變；所有新擴充只限既有倉的 Scope 只模擬路徑（`SimulationOnly`）。

## 支援範圍

- 只支援既有 obligation、既有 Scope 單段 reserve、具既有有效抵押 Farm UserState 的四操作：`deposit-collateral`、`withdraw-collateral`、`repay`、`borrow`，全程只模擬，不簽名、不送出、不查 status。
- 准入明示 stale：obligation 的 stale=1，以及目標／非目標單段 Scope reserve 的 stale=1 可在同一交易一起刷新；**每個准入 stale reserve 本身必須是單段 Scope**（不能因另一 reserve 有 Scope 而放行 stale Pyth）。非此受限分支、非 Scope、新倉、legacy、缺完整 B 維持原拒絕；非 Scope 舊流程與 R11–R13 不變。
- 支援目標及非目標既有 delegated 抵押 Farm 的 V2 自動同步；`repay`／`borrow` 目標 debt farm 必須為空（合法配置維持兩個唯讀 KLend ID 佔位加 Farms program）；**目標 debt farm 一經配置即拒絕**（`UnsupportedConfiguration`）。非目標 stale Scope 可准入；非目標 Farm 配置只核對，不進本次 CPI。
- 首版 **不做 Init**：UserState 已存在（必須已存在且已委派、owner／delegatee 正確）；缺戶一律拒絕，不自動建戶、不申請 Farm 租金、不領獎。**不支援獨立 Farm 操作（無支援獨立 Farm 操作）**（stake／unstake／claim／reward 操作均不提供），也不新增 V1 Farm refresh 或自行拆單。
- T48 已驗收主網**無簽模擬**事實（僅無簽、僅模擬）：原錢包／market／obligation／USDC 目標 `withdraw-collateral --collateral-base-units 1000` 及另存 `deposit-collateral --liquidity-base-units 100` 成功（exit0、`status=simulated`、`submitted=false`、signature／confirmationDigest／expiresAt／nextAction 全 null、warnings 含 `SimulationOnly`、零 signer/send/status、無 preview 落盤、恰一次 `simulateTransaction`、Farm 回讀通過）；其餘原案 `deposit-collateral 1000` → `InsufficientAmount`、`repay 1000` → `NoDebt`、`borrow 1000` → `NetValueRemainingTooSmall`（exit1 完整報告、零模擬／簽送／preview）。**真簽名／送出／上鏈未證**。T47 只建立離線合成重播（`synthetic: true`）與更新手動 smoke 入口，沒有執行任何真主網 RPC；T47 合成劇本不可冒充主網成功。
- **D1 B 真送出只屬非 Scope 舊路徑的受版本審查 production constructor**；所有 Scope 或 stale／Farm 受限計劃一律 `SimulationOnly`，舊有效確認重規劃出受限計劃以 `ExecutionDisabled` 拒絕零效果；主網無簽模擬成功不等於真送出已驗。

## 明示 stale 刷新安全條件

- 同一最終批次 B 必須具完整角色：market、obligation、全部存借及目標 reserve、mints、vaults、wallet ATA、referrer（如需要）、Pyth／Scope 價、同批 Clock（slot=B、有效 Unix 秒）、Farms program、所需 FarmState／UserState 與精確 executable 集合；探索來源只定位，不回填 B。
- 價格只准用當輪 B 的 Scope 事實以**明確新價**逐個刷新 Reserve：禁止同槽無價回退，禁止用舊 `reserve.market_price_sf`／舊價旗標補價；每 reserve 核對輸出價格 bits、發布時間等於該輪事實、`LastUpdate.slot=B`、timestamp 等於 Clock、`stale=false`、`ALL_CHECKS`、TWAP 偏離與累積因子合法；零時間增量只跳過相應利息，不跳驗價。所有相關 reserve（目標＋非目標）逐一合格後才 RefreshObligation，obligation 亦須在 B 清除 stale 且價格旗標完整。
- 指令順序：前置 ComputeBudget／合資格 ATA 建立等 → 非目標 reserve 按 deposits 後 borrows 去重刷新、目標最後一次 → 恰一次 RefreshObligation → 唯一 V2 主操作；每 reserve RefreshReserve 六 meta 維持，中間未用 oracle 按 KLend ID 佔位、末格同一唯讀 Scope feed。
- 收據（同一次 post 回讀）：FarmState／UserState 列 Existing，核 owner、身分、存活、非零 lamports、固定欄位、User 最終 stake 與實際 post obligation 相符及與報價交叉核；Farm 兩總量欄一致並按 B 舊 user 與 post user 有符號差額核增減；stake 不變允許 CPI 略過，獎勵可合法更新不整頁比相等；關倉先確認條件及關閉再驗 user 歸零；非目標僅刷新者 post 必須 fresh，允許目標 reserve／obligation 操作後再 mark_stale（不可要求最後 stale=0）；保留 T24 全部收據驗證，B 與 post 差額不符即使 `err=null` 亦拒絕。

## Farm V2 同步與可執行權限

- 側別：`deposit`／`withdraw`＝Collateral(0)，`repay`／`borrow`＝Debt(1)；僅目標 reserve 相應側配置參與同步。目標配置非空時 deposit／withdraw 主指令索引 14／15／16 為 writable non-signer UserState、writable non-signer FarmState、readonly executable Farms program；配置為空時保留兩 readonly KLend ID 佔位及 Farms program；repay／borrow 維持其佔位表（9／10／12 或 12／13／14）及末尾 deposit reserves。
- B 新增需求由 K 從 action、完整倉與目標配置派生：Farms program `FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr`、UserState PDA `[b"user", FarmState, obligation]`（不得以 wallet 當 seed）、所需 FarmState／UserState；FarmState 8,336 bytes、UserState 920 bytes 並核 discriminator、PDA/bump、owner、delegated、delegatee、authority、market authority 與總量一致。FarmState／UserState 缺失、未讀、跨批不可推定 null；錯側別、單邊填入、對調、額外戶、錯旗標或敏感角色別名一律拒絕。
- 任何 stale／Farm 擴充能力一律只准 `SimulationOnly`：K 從當輪來源上限與擴充能力取最嚴格 usage，不能降級或升級用途；`NoExternalDecode` 不得繞過擴充能力；舊裸 plan 入口遇受限輸入明確拒絕而不丟 usage；舊有效確認在重規劃時回 `ExecutionDisabled` 早於重模擬／signer identity／claim／簽名／送出／status（包含只有非目標 Farm／stale 觸發受限的情況）。成功 simulated 時 `submitted=false`、`signature=null`、`confirmationDigest=null`、`expiresAt=null`、`nextAction=null`、warnings 含 `SimulationOnly`、無 preview 落盤、signer／簽名／send／status 為 0。

## T47 離線重播與真補採分區

- 真實原件分區：T40 主任公開唯讀補採 `fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json`（SHA-256 `c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6`）與 summary（SHA-256 `bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2`）保持原樣不改；T40 manifest／expected-corrected 亦不改。T28 recordings、T29 originals、T37 replay scripts 與 T38 驗收原件全部保留不回歸；`position_farm_capture` 與 `position_scope_capture` 獨立核對原檔 SHA-256 與內容。
- 合成重播分區：`fixtures/rpc/position-farm-mainnet/replay/{deposit,withdraw,repay,borrow}.json` 是四份**合成完整離線腳本**，清單在 `fixtures/klend/position/scope/farm-cli/manifest.json`，全部明列 `synthetic: true`、`syntheticSimulationResponse: true` 與 `explorationResponsesSynthetic: true`。最終 `getMultipleAccounts` 帳戶 bytes 原樣取自 T40 raw（除明列 `syntheticAdjustments` 外不改）；`getGenesisHash`／`getProgramAccounts` 取自 T40 raw；exploration `getAccountInfo` 是 T40 raw 最終帳戶值的合成離線重用（T40 採集只有最終 `getMultipleAccounts`，沒有探索序列）；`getLatestBlockhash`／`getFeeForMessage`／`simulateTransaction`、post 帳戶差額與 `B+5` receipt slot 全是合成回應，**不可冒充真主網模擬結果**；T47 以檔案分區與 manifest 標記確保真實與合成互不冒充。
- 四合成案例：`deposit-collateral --liquidity-base-units 100`（原目標 USDC reserve、無帳戶 bytes 調整）、`withdraw-collateral --collateral-base-units 1000`（原提取 1000 collateral、無帳戶 bytes 調整）、`repay --liquidity-base-units 100`（目標 cbBTC reserve；cbBTC 錢包 ATA 合成調整為 10000000 base units 以求合法，非原錢包真主網成功）、`borrow --liquidity-base-units 1000000`（目標 USDC reserve；合成合法金額以符合淨值規則，非原錢包真主網成功）。每份預設與 `--simulate-only` 均恰一次 `simulateTransaction`、exit 0、`status=simulated`、`submitted=false`、signature／confirmationDigest／expiresAt／nextAction 全 null、warnings 含 `SimulationOnly`、無 preview 落盤、signer／send／status 0。
- 拒絕矩陣：費超限早拒 0 次 simulate、exit 1 完整報告；實際 `err` 模擬失敗恰 1 次 simulate、exit 1；語法錯誤 exit 2，全部無 preview／signer／send／status。Scope／stale／Farm 受限計劃（含只有非目標 Farm／stale 觸發）的舊有效確認 `--execute --confirm-digest` 從正式入口回 `ExecutionDisabled`、exit 1、零效果且原 preview 紀錄不變。
- T47 全程離線：不連網、不讀真金鑰、不碰 keychain、不簽名、不送出、不查 `getSignatureStatuses`；不執行任何 ignored mainnet smoke。

## 手動主網 smoke（opt-in，T47 不執行）

- `crates/host/cli/tests/mainnet_smoke.rs` 的 simulation smoke 保持 `#[ignore]`，只在 `KAMINO_RUN_MAINNET_SMOKE=1` 明示手動執行，不得納入 CI 或發布門檻。支援明選 operation／amount，例如 `KAMINO_SMOKE_OPERATION=withdraw KAMINO_SMOKE_COLLATERAL_BASE_UNITS=1000` 或 `KAMINO_SMOKE_OPERATION=deposit KAMINO_SMOKE_LIQUIDITY_BASE_UNITS=100`；也支援 `repay`／`borrow` 與 `KAMINO_SMOKE_ALL=1`。
- Smoke 會明確檢查並輸出真實結果：`simulated`／exit0、`submitted=false`、signature／confirmationDigest／expiresAt／nextAction 為 null、warnings 含 `SimulationOnly`、無 preview 落盤（preview_files=0）、無 signer 連線、無 `sendTransaction`、無 `getSignatureStatuses`、恰一次 `simulateTransaction`；非成功時如實輸出 `status=incomplete_simulation`（含 exit code 與錯誤碼）或 `status=simulation_failed`，不得把 `cargo test` exit0 當成成功模擬證據，也不得把早拒、離線合成重播或唯讀採集替代主網成功。
