# Kamino Agent Plugin｜Withdraw 與 Stake 交易架構（草案）

**架構設計司提案 · 2026-12-18 · 20261218T1825Z-withdraw-stake-transactions**

本文件是未經批准的設計草案，stage 為 `draft`。本輪只交付架構，不實作交易功能、不改 main、不改版本號。

## 1　需求依據與現況基線

董事長原文（透過董事長辦公廳主任轉達）

> 為 ~/kamino-agent-plugin 設計支援基本 withdraw 與 stake 交易的架構（先只做架構設計，不實作交易功能、不改 main、不改版本號）。

董事長其後新增方向（同一主任轉達）

> 1) 可以寫一個 OpenSSL 插件，讓私鑰通過 OpenSSL 加密儲存；2) 讓 CLI 可以不讀取金鑰就送交易。

現況基線：`~/kamino-agent-plugin` main `@ 671d222`（2026-12-18）。現有 CLI 只有唯讀命令 `bind`、`view`/`show`、`unbind`/`clear`、`query`/`positions`，可加 `--json`、`--network`、`--config`、`--rpc-url`、`--portfolio-url`、`--metrics-url`。既有五層工作區有 12 個 crate：kernel、data、components（task-contract、wallet-binding、positions-query、position-reconcile）、plugins（portfolio、klend、metrics、rpc、store、terminal）、host（cli）。現有正式計劃 `plans/20261217T1514Z-wallet-positions` 與 `plans/20261218T1359Z-live-rpc-portfolio` 明定唯讀；本計劃只新增寫入交易能力，不改既有唯讀計劃的批准內容或既有 R1–R8。

**本機**沒有真實私鑰、passphrase、簽名器或交易簽名程式；本計劃中的所有金鑰與簽名設計都是待實作契約，測試只能用執行時產生的測試金鑰。

## 2　官方證據、產品範圍與未證項

### 2.1 查證來源

查證日期 2026-12-18，來源如下：

- Kamino Docs：`https://docs.kamino.com/llms.txt`、`skill.md`、`learn/lend/withdrawing-assets.md`、`products/lending-vaults/how-it-works.md`、`build/developers/earn/operations/withdraw.md`、`build/developers/liquidity/operations/withdraw.md`、`build/developers/borrow/operations/withdraw.md`、`build/developers/rewards/operations/{stake,unstake,withdraw-unstaked,harvest}.md`、`build/developers/rewards/data/{farm-state,user-position}.md`、`curators/markets/withdrawal-queue.md`、`build/recipes/earn/earn-withdraw-via-api.md`、`build/api-reference/earn/actions/withdraw/kvault-withdraw.md`、`build/api-reference/borrow/actions/withdraw/klend-withdraw.md`。
- Kamino Public API OpenAPI：`https://api.kamino.finance/openapi/json?openapi=3.0.0`（676 KB；查詢後確認公開寫入只有 KTX）。
- Kamino Transactions API（KTX）OpenAPI：`https://api.kamino.finance/ktx/documentation/json`（47 KB）。
- 官方 SDK/IDL 原始碼：
  - `Kamino-Finance/klend-sdk`：`src/idl/{kvault,klend}.json`、`src/classes/vault.ts`、`src/classes/farm_utils.ts`、`src/classes/manager.ts`。
  - `Kamino-Finance/kvault`：`libs/kvault-interface/examples/withdraw.rs`、`programs/kvault/src/lib.rs`。
  - `Kamino-Finance/farms-sdk`：`src/idl/farms.json`、`src/Farms.ts`。
  - `Kamino-Finance/kliquidity-sdk`：`src/idl/kliquidity.json`、`src/Kamino.ts`。
- 本機 OpenSSL 實測：`OpenSSL 4.1.1 1 Dec 2026`（darwin64-arm64-cc）。在 `/tmp` 的臨時目錄動態產生測試用 Ed25519 金鑰，驗證 `genpkey -algorithm ED25519`、`pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -scrypt`、`pkey -pubout -outform DER`、`pkeyutl -sign -rawin`（64-byte 簽名）與 `pkeyutl -verify -rawin` 皆可用。實際產品不把任何測試金鑰或 passphrase 放入版本庫。

### 2.2 KTX 與 SDK 的硬證據

| 來源 | 可證實事實 | 設計影響 |
|---|---|---|
| KTX OpenAPI `paths` | 只有 `/ktx/klend/{deposit,borrow,repay,withdraw}` 及其 `-instructions`、`/ktx/kvault/{deposit,withdraw}` 及其 `-instructions`。沒有 farms stake/unstake、liquidity withdraw、reward harvest 端點。 | Earn withdraw 可用 KTX 或本地 builder；farm 與 liquidity 只能本地建立交易；KLend 即時 withdraw 可用 KTX 或本地 builder。 |
| `POST /ktx/kvault/withdraw` schema | 必填 `wallet`、`kvault`、`amount`；`amount` 文件寫「Amount to withdraw (in decimal format, not lamports), use U64::MAX to withdraw all」；可選 `memo`（≤64 UTF-8 bytes）、`closeUserState`、`useStagingProgram`；回應 `{ transaction: base64 }`；錯誤碼含 `KVAULT_NOT_FOUND`、`TRANSACTION_SIZE_ERROR` 等。`/ktx/kvault/withdraw-instructions` 回應 `instructions` 與 `lutsByAddress`。 | **`amount` 到底是 shares 或 underlying token 未證**：SDK `withdrawIxs` 明寫 shares，KTX 文件則寫 decimal amount 與 U64::MAX 全部。不得在未經 fixture／模擬核實前把它當份額或金額。 |
| Earn withdraw SDK 文件與 `vault.ts` | `vault.withdrawIxs(signer, shares, ledgerInstant, reservesMap, farmState, null)` 明確以 **vault shares** 計；`withdrawIxs` 會產生 `unstakeFromFarmIfNeededIxs`、`withdrawIxs`、`postWithdrawIxs`。文件警告若 vault 有 share farm，未先 unstake 會 `CannotWithdrawZeroShares`；部分 vault 需要 LUT 才塞得進 1,232 bytes。Rust `kvault-interface` `helpers::withdraw::withdraw` 收 `shares` 並在 vault 可用餘額不足時自動從 reserve disinvest。 | Earn withdraw 的 canonical intent 以 **u64 shares**（或 all shares）為輸入；任何 token 數量只是報價／估算，不得當成可簽名精確金額。vault 有 delegated farm 時交易計劃必須包含 unstake 前置指令。 |
| `kvault.json` IDL | `withdraw` 包含 `withdrawFromAvailable`、`withdrawFromReserveAccounts` 帳戶群與 `eventAuthority`、`program`；args `sharesAmount: u64`。另有 `withdrawFromAvailable`、`redeemInKind`。 | 本地 builder 必須驗證 vault state、shares mint／user shares ATA、reserve 列表、token program、KLend 帳戶與程式 id；不能只發一個無前置的 burn。 |
| Liquidity withdraw 文件與 `kliquidity.json` | 官方文件只有 `kamino.withdrawAllShares(strategyWithAddress, signer)`；回傳 `bundle`（`prerequisiteIxs`、`withdrawIx`、可選 `closeSharesAtaIx`）。文件示範 compute limit `1_400_000`、ATA 建立、`POST /luts/find-minimal` 取得最小 LUT、並明說策略自己的 LUT 有 stale entries。IDL `withdraw` 收 `sharesAmount: u64`，帳戶包括 strategy、pool、position、tick arrays、vaults、user ATAs、token mints、shares mint、treasury、二個 token program、memo program、positionTokenAccount、poolProgram、instructionSysvar、eventAuthority。 | 首版只做 withdraw-all（整筆份額），不做部分贖回；需多個帳戶與 DEX 程式、LUT、compute budget；沒有 KTX 端點，只能本地 builder，實作複雜度屬 P1。 |
| Farms 文件與 `farms.json` IDL | `stakeIx` **只支援非 delegated farm**，文件明言 delegated farm（klend reserve 與 kvault farm）沒有 `stakeTokenMint`；`stake` 帳戶 owner（signer）、userState、farmState、farmVault、userAta、tokenMint、scopePrices、tokenProgram，args `amount: u64`（base-unit lamports）。`unstake` args `stakeSharesScaled: u128`（WAD-scaled）。`withdrawUnstakedDeposits` 無 args，需 cooldown 後的 pending withdrawal。 | Farm stake 的範圍只能是非 delegated farm；stake 前可能需要 `createNewUserIx` 建立 UserState，並 prepend `refreshFarmIx` 與（已有 UserState 時）`refreshUserIx`；unstake 與 withdraw-unstaked 是不同交易，冷卻時間來自鏈上 `UserState`。 |
| `farms.json` 其他指令 | 有 `harvestReward`、`withdrawUnstakedDeposits`、`setStakeDelegated` 等，但沒有我們需要的通用 delegated stake。 | harvest／reward claim 不納入本輪；delegated farm 的質押只隨 KLend／KVault 的 deposit／withdraw 發生。 |
| KLend withdraw 文件、KTX 與 `klend.json` | KTX `/ktx/klend/withdraw` 必填 `wallet`、`market`、`reserve`、`amount`（liquidity token 數量），回應 `{transaction}`。IDL 有 `redeemReserveCollateral`（`collateralAmount`）、`withdrawObligationCollateralAndRedeemReserveCollateralV2`，以及隊列 `enqueueToWithdraw`、`withdrawQueuedLiquidity`、`cancelWithdrawTicket`。 | KTX 的 reserve withdraw 不含 obligation 參數；P1 只規劃「錢包 cToken 即時贖回」，不支援 obligation collateral 或提款佇列；隊列在官方文件亦說公開 SDK 尚未有完整用戶 helper。 |
| Portfolio API 文件 | `withdrawTickets` 是提款佇列票據；`staking` section 有 farm、mint、amount、value。 | 持倉查詢結果可作為選目標的來源，但 write 目標在交易前要重新讀鏈上狀態，不能用舊 Portfolio 快照作為可簽名交易依據。 |

### 2.3 範圍表（設計提案，待董事長確認）

| 階段 | 操作 | 目標識別 | 交易計劃（概念） | 不做／風險 |
|---|---|---|---|---|
| P0 | Earn Vault withdraw | `vault`（KVault program id）＋ `shares` 或 `all`；wallet 來自確認的 signer 公鑰／目標 | 讀 vault state、user shares ATA、vault farm（若有）與 active reserves；若有 delegated farm 份額先 unstake；再 burn shares，目標 token ATA（不存在時計畫建立並展示租金）；自動由 vault 從可用 buffer 或 reserve disinvest。以本地 canonical builder 為準，KTX 只作待驗證 adapter。 | 不處理流動性不足的提款票；失敗不建立 queued ticket；KTX amount 語意未證前不用。 |
| P0 | Farm stake | `farm`、`stake_mint`、`amount_base_units` | 驗證 FarmState owner、token.mint、stake program、non-delegated（無 delegated flag／stakeTokenMint 條件）；讀 UserState PDA；未建立則加入 create user state（租金）；refresh farm（scope prices）、refresh user（如存在）、`stake`。 | 不支援 delegated farm；不支援 reward harvest；不支援 lockup 強制解鎖。 |
| P0 | Farm unstake | `farm`、`amount`（WAD-scaled shares） | 讀 UserState active stake、farm state、scope prices；refresh farm/user，`unstake`，產生 pending withdrawal 與 cooldown。 | 冷卻前不能提領；unstake 不等於 withdraw。 |
| P0 | Farm withdraw-unstaked | `farm`、`stake_mint` | 讀 UserState pending withdrawal 與 `pendingWithdrawalUnstakeTs`；未到 cooldown 拒絕（不模擬成功）；到期後 refresh 視需要，`withdrawUnstakedDeposits` 到 wallet ATA。 | 冷卻時間以鏈上為準；不等待迴圈；不自動 claim rewards。 |
| P1 | Liquidity withdraw-all | `strategy`、`share_mint`、`all shares` | 讀 strategy、pool、position、tick arrays、vaults、user shares ATA／token ATAs；建立缺少 ATA、prerequisite、withdraw all、可選 close shares ATA；compute unit 上限、minimal LUT（排除策略自身 stale LUT）。 | 只做全部份額；部分份額不做；無 KTX；不支援 Omni 等其他 vault。 |
| P1 | KLend reserve 即時 withdraw | `market`、`reserve`、`amount`（liquidity token base units） | 驗證 market／reserve 關聯、錢包 cToken ATA、流動性 mint／destination ATA；本地 builder 或 KTX adapter；模擬成功才簽名。 | 不含 obligation collateral，也不含提款佇列 enqueue/cancel/withdraw；若 reserve 即時流動性不足則拒絕。 |
| 不做 | deposit、borrow、repay、multiply、Omni、private credit、swap、limit order、KMNO 治理質押、reward harvest、delegated stake、部分 liquidity withdraw、任意 instruction builder、非 mainnet-beta | — | — | 不在本次需求；若日後加入，重用同一交易邊界與確認規則。 |

**為什麼 P0 先選 Earn + Farms**：Earn withdraw 有官方 KTX 與 kvault-interface 雙重參考，交易流程只圍繞一個程式（KVault，可能呼叫 KLend 帳戶 refresh）；Farms stake/unstake/withdraw 有明確 IDL 與文件流程，能完整驗證「獨立 signer 邊界、不可變確認、模擬、簽名後冪等、冷卻」；Liquidity withdraw-all 的 DEX 多程式帳戶與 LUT 複雜度高，KLend reserve withdraw 的佇列與 obligation 邊界需要更多官方證據，放 P1 可讓安全邊界先落地。此為建議，範圍最終由董事長裁決。

### 2.4 未證項

- KTX kvault withdraw 的 `amount` 單位與 `closeUserState` 實際指令；KTX klend withdraw 是否碰 queue／obligation；KTX 回傳 LUT 與實際 message 版本。
- 每個 P0/P1 操作在 2026-12-18 的實際帳戶集合與模擬行為，只能以錄製 fixture 與手動 opt-in 主網模擬核對，不放入預設 CI。
- OpenSSL 目標部署平台版本矩陣（本次只在 macOS OpenSSL 4.1.1 實測；Linux／其他 macOS 版本待 T1 探測）。
- 實際前端／官方錢包對 stake lockup 或 vault cooldown 的額外提示；鏈上狀態為準。

## 3　四元素

| 四元 | 本案內容 | 狀態由誰持有／推進 |
|---|---|---|
| 物件 | 唯讀 binding（既有）、寫入意圖 `WriteIntent`、已確認意圖 `ConfirmedIntent`、目標快照、報價／界限、交易計劃 `TransactionPlan`、未簽訊息 `UnsignedMessage`、已簽交易 `SignedTransaction`、簽名 `Signature`、模擬結果、送出／確認證據、`WriteReport`、signer 公鑰與 socket 設定、金鑰庫（只在 signer process） | 不自行改變；全是帶型別的純資料，只有 host 注入的任務結果與確認事件能產生新值 |
| 操作 | 驗證意圖、金額單位轉換、建立 canonical transaction plan（各協議插件內私有 pure 函數）、交易編譯／解析／大小檢查、摘要計算、簽名驗證、模擬結果分類、確認狀態歸約、signer 協議編解碼、OpenSSL 金鑰格式解析／加密解密錯誤分類 | 私有純函數，只讀輸入產生答案；無 I/O、無隱藏時鐘、無金鑰副作用 |
| 任務 | 交易授權／確認任務、交易執行任務、Solana 交易編譯任務、協議交易計劃任務（KVault／Farms／KLiquidity／KLend）、signer client 任務、openssl signer 任務（只在 signer process）、tx-submit RPC 任務、終端預覽／確認／輸出任務 | 每個任務只持本次進度，消費操作答案與注入的埠結果；逾時、重試、輪詢不進任務狀態表 |
| 行動者 | **CLI Host**（`kamino-agent`）：只讀 binding、建立未簽交易、連 signer socket、送交易；**Signer Host**（獨立 `kamino-signer` 程序）：持有金鑰路徑與 OpenSSL、回應簽名；兩者各自為一個 actor | CLI Host 以表驅動 Host 任務狀態機推進本次命令；Signer Host 只處理 signer 協議請求，不執行 CLI 命令、不送交易、不改 binding；計時、重試、退避、提示時間由各自 Host 在狀態表外排程 |

「CLI 不讀取金鑰」的架構含義：**CLI Host 行程的依賴圖、型別、設定與執行檔都不含 OpenSSL、金鑰檔案路徑或 passphrase 處理**；它只持有 signer socket 位址與 signer 公鑰，將未簽訊息 bytes 交給獨立 Signer Host，收取簽名後再本地驗證並送出交易。簽名者金鑰只在 Signer Host（及其 OpenSSL 子程序）記憶體中短暫存在。詳見 §5。

## 4　五層歸屬

保持既有五層與依賴方向，新增的 crate 如下（T1 先建立可編譯骨架與共用宣告，後續 PR 各自填入實作）：

| 層 | 既有／新增位置 | 持有與讀取的宣告 | 不可出現 |
|---|---|---|---|
| kernel | 不改 | 既有 `machine!`、`data!` 形式 | 任何產品名、交易指令、金鑰、網路細節 |
| data | `crates/data/shared` 新增純資料形狀：`WriteOperation`、`WriteIntent`、`AmountSpec`（`SharesAll`／`SharesBaseUnits(u64)`／`BaseUnits(u64)`）、`WriteTarget`（`EarnVault{vault}`／`Farm{farm,stake_mint}`／`LiquidityStrategy{strategy,share_mint}`／`KlendReserve{market,reserve}`）、`SignerPublicKey`、`SignerSocketPath`、`SignerIdentity`、`TransactionPlan`、`InstructionPlan`、`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignedTransaction`、`SimulationOutcome`、`QuoteEstimate`、`FeeBound`、`CooldownInfo`、`WriteReport`、`WriteStatus`、`WriteErrorCode`、`ConfirmationDigest`、`SignedEnvelope`；`task-contract` 新增 `TaskKind` 與 `WriteAuthority` 值（見下） | 行為、I/O、OpenSSL 型別、金鑰 bytes、SDK 型別、socket 呼叫、HTTP 或檔案路徑 |
| components | 新 `crates/components/write-transaction`：交易意圖驗證、preview／確認綁定、執行政策（單次簽名、同 bytes 重送、未知不重簽、界限檢查、終態歸約）的任務狀態機；讀 data／task-contract 及 Host 傳入的抽象任務回答 | 只讀共用資料、任務宣告；以注入的任務 handle 推進；不命名插件或 host；不持有金鑰或網路客戶端 | OpenSSL、金鑰格式、檔案系統、HTTP、RPC method、KTX、Solana program id、交易序列化細節、具體產品分支、重試與計時 |
| plugins | 既有：`portfolio`、`klend`（擴充 reserve withdraw 計劃）、`rpc`（保留唯讀；或提供共享 RPC 讀取埠）、`metrics`、`store`（不改）、`terminal`（新增交易 preview、確認輸入、write report 文字／JSON 投影）。新增：`solana-tx`（交易 message 編譯／解析／大小檢查／digest，private pure）；`kvault`（Earn withdraw 目標解析、帳戶／quote、canonical instruction plan）；`farms`（stake／unstake／withdraw-unstaked 目標解析與 plan）；`kliquidity`（P1 withdraw-all plan）；`signer-client`（Unix socket 協議 client，只送訊息 bytes／取簽名，**不含 OpenSSL、不讀金鑰**）；`openssl-signer`（OpenSSL 金鑰庫讀取／解密／Ed25519 簽名；只被 Signer Host 連結，不被 CLI Host 連結）；`tx-submit`（Solana JSON-RPC blockhash／simulate／sendTransaction／signatureStatuses，注入傳輸埠） | 各自只讀 data／task-contract（若有自身協議宣告）；插件互不依賴、不依賴 host 或元件實作；不判定整體確認政策；不持有共享設定寫入授權 | Host／其他插件實作、元件實作、確認政策分支、金鑰明文、重試／等待狀態、KTX HTTP 呼叫（KTX adapter 如日後需要留在 protocol plugin 或 host 組裝，不得把 opaque tx 直接簽名） |
| host | `crates/host/cli`：新增寫入命令路由、預覽／確認流程、Signer client 連線、tx-submit 與協議插件按值組裝、Host 表外逾時重試退避；唯讀命令路由保持不變。新 `crates/host/signer`（`kamino-agent-host-signer` 套件、`kamino-signer` 執行檔）：獨立 Signer Host，載入 signer 設定（socket、金鑰路徑由 signer 自己持有）、接受 socket 請求、以 `openssl-signer` 任務解密／簽名、零化、審計；不依賴 CLI host crate，不送交易 | 只以任務宣告按值注入；CLI Host 的相依樹不得包含 `openssl-signer`、`openssl` crate 或任何金鑰解析器；Signer Host 不解析交易意圖、只簽 Ed25519 訊息 bytes；計時與等待在狀態表外 | 業務規則（金額界限、確認政策）在 host 重算、直接呼叫插件純函數、state machine 內的 sleep／retry 狀態、binding store 內的任何金鑰或寫入交易設定、把 passphrase／私鑰放入命令列／環境變數／日誌 |

### 4.1 共用宣告（T1 contract outputs）

- **`TaskKind` 新增**：`ParseWriteIntent`、`ConfirmWriteIntent`、`PrepareTransaction`、`CompileTransaction`、`CollectProtocolPlan`（或各協議專屬 task kind：`PlanKvaultWithdraw`、`PlanFarmStake`、`PlanFarmUnstake`、`PlanFarmWithdrawUnstaked`、`PlanKliquidityWithdrawAll`、`PlanKlendReserveWithdraw`）、`SimulateTransaction`、`SignMessage`、`SubmitTransaction`、`CheckSignatureStatus`、`ProjectWriteOutput`。具體列舉於 T1 的 contract 測試中，本文件不以其為固定命名，重點是可表驅動且可由 Host 依值分派。
- **`WriteAuthority` 新增**：`SignExactDigest`（只允許 `openssl-signer` 任務）、`ExternalTransactionBroadcast`（只允許 `tx-submit` 送出任務）。Host 仍獨佔既有 `HostExclusiveSharedWrite` 的本地 binding 寫入；交易送出不是本地設定寫入，不存進 binding。
- **寫入報告**：`WriteReport` 是唯一輸出依據，文字與 JSON 都從它投影；包含 schemaVersion（建議 `cli-output/v1` 的 `command=withdraw|stake|...` 新變體，或獨立 `tx-output/v1`，T1 定案且不改既有唯讀 schema）、命令、操作、wallet、network、target、amount（base units + exact decimal + unit）、preview digest、signer public key、status、signature（如已有）、slot／confirmedAt／expiresAt、fee／rent 估計與實際、warnings、issues、nextAction。任何欄位都不得含私鑰、passphrase 或金鑰內容。

### 4.2 交易計劃與 KTX 的邊界

每個協議插件只交出 **canonical `TransactionPlan`**：離散指令（program id、account metas、data bytes、signer 旗標、writable 旗標）、必要 compute unit limit、需要解析的 LUT 位址、前置條件（例如缺少 ATA／UserState 要建立）、以及預估費用／租金。交易 plan 是可驗證的資料，不是 base64 blob。

- **本地 builder 優先**：P0 的 Earn withdraw 與 Farms 指令由 protocol plugin 依 IDL 與已解碼帳戶資料建立 canonical plan；產生的交易可用固定樣本、帳戶資料與 IDL 向量獨立檢查。
- **KTX 只作可選 adapter**：若日後啟用 KTX（例如條目較少的 Earn withdraw），Host 必須先把回傳的 base64 transaction **解碼**成 `TransactionPlan`，由 `solana-tx` 驗證所有指令、program id、帳戶、金額、簽名者與 fee payer，重建出等價 canonical plan；與本地 plan 不一致、含未知程式或額外指令即拒絕。**絕不簽未解析／未對照的 KTX blob**。KTX 的 `amount` 單位未證前，不接 KTX kvault withdraw。
- **交易大小／LUT**：交易編譯後必須 ≤ 1,232 bytes；需要時由 Host 讀取 plugin 指定的 LUT 帳戶（只讀 RPC getAccountInfo），`solana-tx` 以 v0 message 壓縮並驗證。若壓縮後仍超限，回報交易過大、不自動拆成多個未確認交易；需要前置交易（例如 ATA／UserState 建立）由 preview 明確列出並經同一確認涵蓋，主交易與前置交易分開簽名／送出時各自有明確狀態，不以部分成功冒充完成。
- **compute unit／priority fee**：plan 指定 compute unit limit（例如 Liquidity withdraw-all 參考 SDK 1.4M）；優先費與 fee cap 由確認的 `FeeBound` 約束；超出上限不簽或要求重新確認。費用估算來自 RPC `getFeeForMessage`／simulate 結果；估算失敗不可默默當 0，顯示 unknown 並要求使用者接受上限或拒絕。

### 4.3 既有唯讀路徑的影響

- `bind`／`view`／`unbind`／`query` 的命令表、插件、JSON／文字輸出與 `store` 完全不變；新增的 write task 只出現在 write 命令路由。唯讀命令啟動時不得連 signer、讀 signer 設定、建立 tx-submit 或載入金鑰插件。
- `stores` 的 binding 設定 schema 不新增 signer 或金鑰欄位；`Binding` 仍只是查詢目標，不授予簽名權。寫入命令的 wallet 由 `--wallet` 或當前唯讀 binding 提供（唯讀），但 signer 公鑰必須等於確認錢包；不自動改變 binding。
- 新增 `data` 形狀是 additive；既有 `Observation`／`Report`／JSON schema 不改。若 write report 選擇新 schema，舊查詢仍為 `cli-output/v1`。
- 版本號：本計劃不改任何 workspace／crate／manifest 版本；所有新 crate 沿用 workspace version。

## 5　簽名與金鑰安全邊界

### 5.1 威脅模型與資產

要保護的資產：(a) 私鑰 seed／已解鎖金鑰；(b) passphrase；(c) 授權簽名（避免未經確認的交易被簽）；(d) 交易發送權（避免錯誤／重複送出）。威脅包括：同使用者惡意程式讀取可讀檔案／記憶體／process list；CLI 被注入未知交易或遭替換；RPC/KTX 惡意回應；shell history／環境變數／日誌／錯誤訊息／JSON 洩漏；swap／core dump／備份／版本庫誤存；signer socket 被其他本機使用者冒用；重放簽名請求。作業系統層面：同一 UID 的使用者程序只要能讀金鑰檔（即使加密）仍可嘗試離線破解 passphrase；「CLI 不讀金鑰」是程式與行程邊界證明，不是對抗已取得同 UID 權限的惡意程式之絕對隔離；更強隔離可用獨立 OS 使用者、硬體錢包或簽名專用主機（列為選項）。

### 5.2 金鑰庫格式與 OpenSSL 用法（提案）

金鑰庫只由 Signer Host／`openssl-signer` 讀寫；CLI／Host 不接觸檔名或內容。

| 項目 | 設計 |
|---|---|
| 金鑰類型 | 只支援 Solana 所需的 **Ed25519** 金鑰。公開地址 = 32-byte Ed25519 public key 的 Base58；與現有 `WalletAddress` 相容。不接受 RSA／EC／X25519／未加密私鑰作為寫入簽名金鑰。 |
| 檔案格式 | **PKCS#8 v1 加密 PEM Ed25519**：檔頭 `-----BEGIN ENCRYPTED PRIVATE KEY-----`。由 OpenSSL 產生：`openssl genpkey -algorithm ED25519` 後以 `openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256` 加密（可選 `-scrypt` 或 PBKDF2 iterations；T1 鎖定最低參數與版本矩陣）。拒絕未加密的 `BEGIN PRIVATE KEY`、非 Ed25519 OID、多個 PEM block、截斷或非 PEM 二進位檔。 |
| 加密參數 | 提案預設：PBES2 + PBKDF2-HMAC-SHA256 + AES-256-CBC，iteration 數至少 600,000（以目標平台效能為準，T1 定案並記錄）；或 scrypt（OpenSSL `-scrypt`）。不使用無完整性保護的 legacy PEM、DES、RC4、MD5。解密失敗只回固定 `WrongPassphrase` 或 `KeyUnreadable`，不區分細節給遠端呼叫者、不重試自動爆破（Signer Host 限制嘗試次數與延遲）。 |
| 公鑰／地址推導 | `openssl pkey -in key.enc.pem -passin fd:<fd> -pubout -outform DER`，解析 SPKI（Ed25519 OID 1.3.101.112，32-byte raw public key）；驗證與 signer 設定中的錢包／呼叫端確認錢包相符。 |
| 簽名 | `openssl pkeyutl -sign -rawin -inkey key.enc.pem -passin fd:<fd> -in <message-fd/file> -out <sig-fd/file>`：Ed25519 直接簽完整 message bytes（不 prehash），輸出 64 bytes raw signature；或使用 OpenSSL EVP API（Rust `openssl` crate）作等價操作。驗證：Host／signer 以 Ed25519 verify 簽名對應費付人公鑰。檔名、訊息檔與簽名檔不是秘密，但仍在私密暫存目錄（0700，立即 unlink）或記憶體 fd／pipe 處理；passphrase 只以 stdin／繼承 fd 傳給子程序，不出現在 argv、環境變數、shell、日誌或檔案。 |
| Passphrase 提供 | 由 Signer Host 直接從使用者 TTY（不 echo，直接 `/dev/tty` 或同等安全提示）或繼承的 passphrase fd／askpass 取得，絕不經 CLI Host。策略（每次輸入 vs 解鎖快取）待董事長決定（§10）。解密後／快取的金鑰或 passphrase 以 zeroizing buffer 保存，drop／鎖定／逾時時覆寫；使用 `mlock` 盡力避免 swap、`setrlimit(RLIMIT_CORE, 0)` 防止 core dump；金鑰檔備份／swap 不在本工具處理範圍，文件警示。 |
| 檔案與目錄權限 | 金鑰檔必須 regular file（非 symlink）、owner 為實際執行 Signer Host 的使用者、mode 0600（拒絕 group/other 任何位元；建議父目錄 0700，不強制但警告）；檢查 hard link 數量（建議 1）；不跟隨 symlink；建立金鑰時以 0600 原子建立、拒絕覆蓋；不放在版本庫工作樹（文件建議放 `~/.config/kamino-signer/` 或同級私密目錄；若路徑在 repo 內預設拒絕，除非明確 override）。 |
| OpenSSL 依賴與版本 | 支援系統 OpenSSL CLI 子程序或 Rust OpenSSL binding；提案採 **Signer Host 內使用 OpenSSL CLI 子程序**（固定絕對路徑、`env_clear`、不用 shell、驗證版本與 Ed25519 能力），讓 CLI 行程不連結 OpenSSL，且簽名子程序短暫存在。版本探測：啟動時執行受信任絕對路徑 `openssl version` 與最小 capability probe（產生生測試金鑰或查 list 不一定足夠），不支援時 fail closed；T1 定義支援矩陣（至少 OpenSSL 3.x 與本機 4.1.1 已實測）。若用 Rust binding，需明確處理 linked OpenSSL 版本、`OPENSSL_cleanse`／EVP_PKEY_free 與 crate 依賴只限 `openssl-signer` 插件，不進 CLI 相依樹。 |
| Failure handling | openssl 不存在／版本不符／無法建立子程序／解密失敗／passphrase 錯誤／演算法不支援／簽名長度非 64／驗簽失敗／子程序逾時／被 signal 終止／PEM 損壞／權限錯誤／socket 權限或 peer 不符→固定錯誤碼、零簽名、關閉所有 fd、終止子程序、必要時清除金鑰快取；不 panic、不把 stderr（可能含 OpenSSL 細節）直接回顯，不退回明文或環境金鑰。 |
| 金鑰生命週期 | 金鑰由 Signer Host 的初始化工具（或使用者用 OpenSSL 指令）產生／匯入；私鑰永不以明文落盤。匯入既有 Solana keypair JSON（若支援）須在記憶體 pipe 轉成 PKCS#8 加密 PEM，原明文檔不複製、不暫存；輪替時新檔寫入後原子替換並保留舊公鑰審計，舊金鑰由使用者銷毀；本工具不自動上鏈轉移資產。 |

**本機實測證據**：OpenSSL 4.1.1 上，`genpkey -algorithm ED25519` 產生 48-byte PKCS#8 DER（含 32-byte seed）；`-scrypt` 模式產生 `ENCRYPTED PRIVATE KEY`；`pkey -pubout -outform DER` 得 44-byte SPKI（`302a300506032b6570032100` + 32-byte pubkey）；`pkeyutl -sign -rawin` 得 64-byte 簽名且 `-verify -rawin` 顯示 `Signature Verified Successfully`。不同 OpenSSL 版本的 cipher/PBKDF2/scrypt 支援須由 T1 探測矩陣確認，不從單一版本推論全部平台。

### 5.3 Signer 邊界的替代方案評估

「CLI 不讀金鑰」的可證明程度取決於簽名者與 CLI 是否同一行程、是否由 CLI 啟動、以及 CLI 是否持有金鑰路徑或 passphrase。四種選項：

| 選項 | 行程與金鑰位置 | 威脅模型 | 權限與可驗收方式 | 成本／取捨 |
|---|---|---|---|---|
| **A. 獨立本地 Signer Host + Unix domain socket（建議基線）** | CLI Host 與 `kamino-signer` 兩個獨立行程；金鑰檔、passphrase、OpenSSL 只在 Signer Host（及短暫 OpenSSL 子程序）；CLI 只持有 socket 路徑與 signer 公鑰 | 隔離 CLI 被注入惡意交易、CLI 被替換、日誌／崩潰洩漏金鑰的風險；簽名請求仍需使用者確認意圖；同 UID 惡意程式若取得 socket 可發送待簽訊息（signer 需 peer UID／socket 0600 與可選每請求確認）；不防同 UID 直接讀加密金鑰檔離線破解 | CLI／Host binary 不相依 `openssl-signer` 或 OpenSSL；socket 目錄 0700、socket 0600、peer UID 檢查；協議只收 message bytes；測試以 fake socket server + 可選 strace/系統呼叫審計證明 CLI 行程未開啟金鑰檔；signer 獨立測試動態產生金鑰 | 需管理 signer 啟動／socket 權限；使用者體驗需先啟動 signer；最清楚、可測試的邊界；若把 signer 跑在獨立 OS 使用者或硬體簽名器可加強隔離 |
| B. in-process signer 插件（CLI 同行程連結） | CLI 行程內載入 `openssl-signer`；私鑰在 CLI 行程記憶體 | 同行程任何記憶體讀取／core dump／惡意插件可接觸金鑰；金鑰路徑與 passphrase 可能在同一行程；難以證明 CLI 未接觸金鑰 | 只能靠 crate 邊界、型別私有、依賴掃描證明「host 原始碼不呼叫」；OS 層無法區分 | 實作與 UX 最簡單；不符合「CLI 不讀金鑰」強證明要求；不建議作預設 |
| C. 每次由 CLI／host 啟動 `openssl` 子程序 | 私鑰由暫時的 openssl 子程序解密；CLI 行程持有金鑰路徑，若是 CLI 取得 passphrase 則 CLI／其記憶體也有 passphrase | 子程序短暫；但 CLI 必須知道金鑰路徑、可能處理 passphrase、子程序繼承 fd／環境／暫存檔與 ptrace 風險；行程列表可見路徑；CLI 行程一旦被注入可直接再啟 openssl 簽任意訊息 | 需證明 CLI 從不讀金鑰檔、passphrase 由獨立來源注入子程序；需 strace 檢查子程序與 fd；權限與環境清理困難；仍可作 signer 插件內部的實作細節（Signer Host 內呼叫 openssl 子程序），不等於 CLI 直接呼叫 | 不需常駐 daemon；但 CLI 接觸金鑰路徑／passphrase 的風險高，驗收較難；不符合「CLI 只建立未簽交易交出去」的最乾淨邊界 |
| D. 外部硬體錢包／外部簽名服務（未來 provider） | 金鑰在硬體或遠端服務；本機只收簽名 | 實體／服務信任、供應鏈、釣魚確認；隔離最強之一 | 同一 signer protocol 的 provider 介面；使用者 presence 確認；模擬器／硬體測試向量 | P0 不實作；協議保留 provider 欄位與錯誤碼即可；需董事長決定是否納入日後版本 |

### 5.4 建議的 Signer 協議與「CLI 不讀金鑰」可證明性

本架構基線採 **選項 A**（待董事長確認，選項 B/C 會改變邊界）：

- **CLI Host → Signer Host** 經 Unix domain socket（預設於使用者私密 runtime 目錄，socket 0600、父目錄 0700；不支援 TCP，不聽網路）。協議版本化（JSON 長度前綴或等價 canonical 編碼），只含：
  - `GetIdentity`：無參數；回 `protocol_version`、`scheme=ed25519`、`signer_public_key`（Base58／32 bytes）、`network_supported=[mainnet-beta]`。
  - `SignMessage`：`request_id`、`message_bytes`（完整未簽訊息序列化 bytes，base64；有長度上限，絕不是交易 blob 或任意 file path）、`message_sha256`、`network=mainnet-beta`、`context`（如 operation 類別／確認 digest 的可公開摘要）。Signer 不解析 Solana 交易，只驗證訊息長度、網路、digest 一致；回傳 `signature` 或固定 `error_code`。
  - 不提供「簽任意檔案／任意 hash／任意文字」或匯出私鑰的請求；不允許路徑、URL、命令、環境變數參數。
- **權限與授權**：socket 由 Signer Host 建立且拒絕已存在且非自己的 socket；accept 時檢查 peer UID 等於 signer 使用者（Unix `LOCAL_PEERCRED`／`getpeereid` 或等價平台實作；T1 鎖定 macOS/Linux 方法）；限制 frame 大小與逾時；同一時間只允許有限請求；可選要求 signer 端也顯示待簽 digest 並由使用者確認（若採 passphrase 每次輸入，本身即有人為在場；快取解鎖時是否需要 signer 端確認列為選項）。請求只待簽訊息，不含金鑰、passphrase 或錢包路徑。
- **CLI Host 的驗收邊界**：
  1. **編譯期相依樹／符號檢查**：`cargo tree -p kamino-agent-host` 與其二進位不得包含 `openssl-signer`、`openssl`、任何金鑰解析／PEM 函式庫；`kamino-agent` binary 內不得出現 `PRIVATE KEY`、`pkeyutl`、`genpkey`、`passphrase` 處理符號（以測試／CI 掃描驗證）。
  2. **型別與原始碼掃描**：Host／`signer-client`／`terminal` 型別中不存在私鑰、passphrase、keystore path 欄位；原始碼 grep 禁止字串與 API；`compile_fail` 證明金鑰型別不可從 CLI crate 匯入。
  3. **協議測試**：fake signer server 斷言 CLI 送出的請求只有 message bytes、digest、network、request ID，沒有檔案路徑、私鑰或 passphrase；CLI 收到簽名後在本地驗證 Ed25519 簽名才組裝交易送出。
  4. **行動者測試**：整合測試啟動獨立 `kamino-signer` 程序（動態產生測試金鑰與 passphrase），確認只有 signer 行程開啟金鑰檔、CLI 行程只連 socket；在支援的 CI 平台以 `strace`／`fs_usage` 等系統呼叫追蹤（可選 opt-in e2e）驗證 CLI 行程 `open/openat` 清單不含金鑰檔；無系統呼叫工具時至少以 OS 權限隔離（signer 以另一 OS 使用者執行，CLI 使用者無金鑰目錄讀取權）作驗收選項。
  5. **秘密衛生測試**：在 CLI 參數、環境變數、設定、日誌、stdout/stderr（含 JSON／錯誤）、binding 檔、測試輸出中掃描測試 passphrase 與私鑰 seed 不得出現；測試金鑰只在執行時於私有暫存目錄產生，測試結束刪除。
- **CLI 送出交易**：CLI 取回簽名後，以 `solana-tx` 組裝 signed transaction（或驗證 signer 回傳的簽名）、驗證簽名對應確認錢包、再交 `tx-submit` 的 `sendTransaction`；簽名 bytes 本身是公開資料，可出現在報告的 signature 欄位，但金鑰永不離開 Signer Host。
- **Signer Host 不依賴 CLI Host**：`crates/host/signer` 只依賴 data、task-contract、kernel、`plugins/openssl-signer`；不依賴 CLI 的 `host/cli`、terminal、protocol plugins；`kamino-signer` 不執行 `query`、不連 Portfolio/KTX、不改 binding。

## 6　交易流程與狀態機

### 6.1 端到端次序

```mermaid
sequenceDiagram
  participant U as User
  participant C as CLI Host
  participant P as Protocol Plugin
  participant S as Signer Host (Unix socket)
  participant R as Solana RPC / KTX
  C->>P: ResolveWriteTarget(intent) — 讀鏈上狀態
  R-->>C: accounts/slot/farm/vault state
  C->>P: BuildTransactionPlan(intent, snapshot)
  P-->>C: canonical TransactionPlan + quote/bounds
  C->>C: Preview / immutable intent + confirmation digest
  U->>C: 明確二次確認（綁定 digest）
  C->>P: Compile/simulate（未簽）
  R-->>C: simulation outcome + fee/units + blockhash
  alt 模擬失敗或超出 bounds
    C-->>U: 拒絕（未簽名、未送出）
  else 可簽
    C->>S: GetIdentity / SignMessage(exact unsigned bytes)
    U->>S: passphrase / signer 端確認（依政策）
    S-->>C: signature + signer public key
    C->>C: verify signature == confirmed wallet, assemble signed tx (frozen)
    C->>R: sendTransaction(signed bytes, signature)
    R-->>C: signature / already processed / error
    C->>R: getSignatureStatuses / confirm until terminal or timeout
    C-->>U: WriteReport (confirmed/failed/unknown + signature)
  end
```

次序設計要點：

1. **先讀鏈上狀態再報價**：protocol plugin 以當前帳戶資料（slot 記錄）建立 plan 與 quote；不得用舊 Portfolio 快照建立可簽名交易。若讀取失敗、slot 不一致或缺少必要帳戶，回報缺口，不簽名。
2. **先預覽再確認，再建構／模擬，再簽名**：預覽時已能顯示目標、精確 base-unit 數量、預估收到／支付數量與 bounds、租金／費用上限、建立帳戶、任何 unstake／refresh 前置指令、cooldown 與不可逆警告。為避免 blockhash 過期迫使使用者重複確認，**確認綁定的是不可變意圖、目標、金額、收款人、費用上限、租金上限、quote bounds 與政策版本**；build／simulate 可以取得新的 blockhash 與等價帳戶，但重新驗證交易內容仍在已確認界限內。若任何實質欄位改變（目標、mint、數量、收款人、signer、額外指令、費用／租金超過上限、quote 超出 bounds、帳戶建立變多），確認失效，必須重新預覽／確認。
3. **模擬在簽名前**：`simulateTransaction` 對未簽／已簽但 `sigVerify:false` 的訊息執行，`replaceRecentBlockhash:false`，保存結果（err／logs／units／accounts）。只要 err 或預期帳戶／租金變更不符，不簽名、不送出。模擬成功後才呼叫 signer。
4. **簽名一次**：signed transaction bytes 凍結；簽名後不再改動任何 bytes。Host 以簽名公鑰與確認錢包比對，失敗不送出。為避免等候 passphrase／signer 端確認期間 blockhash 過期，Signer Host 應在短時限內回應；若在簽名前過期，因尚未產生簽名也未廣播，Host 可在同一確認的 intent bounds 內重取 blockhash、重建並重新模擬；若簽名後、任何送出前 blockhash 已過期，不得送出也不重簽，回報 `ExpiredBeforeBroadcast`，新嘗試須重新確認。
5. **送出後只重送同一 signed bytes**：見 §6.3 冪等表。
6. **時間與等待在 Host 外**：任何 RPC 逾時、重試、退避、確認輪詢都是 Host 在狀態表外的排程，不進入 component state machine。狀態機只接受離散的結果事件（例如 `SimulationPassed`、`Signed`、`Submitted`、`StatusFound`、`StatusUnknown`），可在虛擬時鐘下窮舉。

### 6.2 確認綁定與不可變目標

- `WriteIntent` 由命令列／輸入驗證後凍結：`command`、`operation`、`network`（只 mainnet-beta）、`wallet`（目標 wallet，等於 signer 公鑰）、`target`（vault／farm＋mint／strategy＋share mint／market＋reserve）、`amount`（精確 base units 或 all-shares）、`source/destination`（由目標與 wallet 推導並在 preview 顯示）、`max_fee`／`max_rent`／`quote_bounds`、`policy_version`、`confirmation_nonce`。目標帳戶與錢包綁定後不可由後續 RPC 回應替換；protocol plugin 只能驗證或回報不符。
- `Preview` 包含所有使用者需要判斷的欄位（文字與 JSON 投影自同一 `Preview`）：wallet／network、operation、product、target address、token mint／symbol／decimals、amount base units + decimal、預估 receive（含 quote 時點／來源／bounds）、rent、estimated fee／compute、建立帳戶、前置交易、warning（不可逆、cooldown、lockup、vault 流動性、KTX／RPC 風險）、policy、confirmation digest。
- `ConfirmationDigest = SHA-256(version || canonical(intent fields) || canonical(bounds) || signer_pubkey || policy_version)`（固定欄位順序、明確長度前綴，T1 定案）；確認輸入必須匹配 digest（文字模式要求輸入表示同意的片語或完整 digest；非 TTY／JSON 模式需第二階段 `--confirm-digest <hex>`；不得有 `--yes` 預設通過）。digest 只公開摘要，不涉密鑰。
- Host 不保存確認狀態到跨行程檔案；每次執行重新建立並驗證 digest；若兩階段分開執行，第二階段重建相同意圖／bounds 並比對 digest，任何差異要求重新預覽。避免 stale confirmation 與背景自動化誤簽。
- **未知／不可確認結果**：若已經簽名或送出但無法取得鏈上確認，報告 `Unknown`／`Unconfirmed`，顯示 signature（若已有）與查詢方式；不得自動以新 blockhash 重簽。使用者要重試須明確建立新 intent／新確認（新 attempt），並在報告標示先前 signature。

### 6.3 簽名後冪等、重送與失敗表

Solana 交易以 signature 為身分；同一份 signed bytes 重送不會新增第二筆有效交易；以新 blockhash 重建再簽會產生不同 signature，有重複執行風險。因此：

| 情境 | 事件 | 狀態／動作 | 禁止 |
|---|---|---|---|
| 送出前任何失敗（讀取、確認、建構、模擬、signer 拒絕） | 各失敗事件 | `Refused`／`FailedBeforeSignature`；不簽或不送出；只有未簽計畫，無鏈上效果 | 不得跳過模擬或確認；不得退回預設金鑰 |
| signer 回簽名後驗簽失敗或公鑰不符 | `SignatureInvalid` | `SigningFailed`；不送出 | 不得把簽名寫入報告當成功；不得重試同一請求無限次 |
| `sendTransaction` 成功回 signature | `Submitted` | 進入 `Submitted`／`Confirming`，保存凍結 signed bytes、signature、blockhash expiry | 不得重建交易 |
| `sendTransaction` 回 duplicate／already processed／signature 已存在 | `DuplicateAccepted` | 視為同一 signature 已受理，轉查 status；不計為新送出 | 不得重簽新 signature |
| RPC timeout／connection reset／429／5xx／無回應（送出後） | `Ambiguous` | `SubmittedUnknown`；先查 `getSignatureStatuses`；若尚未見且 blockhash 未過期，Host 可在排程中重送**同一 signed bytes**（有界次數）；若 blockhash 已過期且查無鏈上紀錄→`Expired`／`Unknown` | 不得換 blockhash／重簽／重建／自動改送其他 RPC 端點 |
| 查得 status `processed`／`confirmed`／`finalized` | `StatusFound` | 依 commitment 推進；`finalized` 才標最終（若 policy 接受 confirmed 可標 confirmed 並註明未 finalized）；保存 slot | 不得因輪詢逾時把 already confirmed 當 failed |
| RPC 回 transaction error（preflight 或確認失敗） | `TransactionFailed` | `Failed`；記錄 error 與 signature（若已廣播）；可讓使用者決定新嘗試 | 不得自動重建新交易重試（雙花／重複操作風險） |
| blockhash 過期且 signature 從未見於鏈上 | `Expired` | `NotConfirmed`（不宣稱 failed 或成功）；告知可能已丟棄；新嘗試需新確認 | 不得自動重簽 |
| 前置帳戶建立交易成功但主交易失敗 | `PrerequisiteConfirmed` + `MainFailed` | 報告前置已確認、主交易未完成；主交易重試需新確認且重新讀鏈上狀態（帳戶可能已存在） | 不得重複建立 ATA／UserState 而不檢查；不得把部分成功當操作完成 |

`Confirmed` 定義：收到可信 RPC 對該 signature 的 `confirmed`／`finalized` 狀態且無 error；`Failed` 需有鏈上／模擬確證（例如 transaction error、blockhash 到期且確認從未存在——後者標 `NotConfirmed` 更準確）。所有不確定一律 fail-closed，不以超時猜測。

### 6.4 組件狀態機（表驅動）

新增 `components/write-transaction` 內至少兩個任務狀態機（T1 以 `machine!` 宣告並做 bounded-exhaustive；以下為概念表，事件名以 T1 contract 為準）：

**授權／確認任務**：

| 階段 | 接受事件 → 去向 |
|---|---|
| `Draft` | `IntentValid` → `Previewed`；`Rejected`（壞輸入／未支援／非 mainnet／金額越界）→ `Refused`；`TargetRead { accounts, slot }` 失敗 → `Failed` |
| `Previewed` | `Confirmed { digest }` 匹配 → `Confirmed`；`Declined`／`Expired`／`DigestMismatch` → `Cancelled`／`NeedsPreview`；`StateChanged`／`BoundsExceeded` → 回到 `Previewed`（新 digest）或 `Failed` |
| `Confirmed` | 交給執行任務；`PlanChangedWithinBounds` → 保持 `Confirmed`（重新編譯但政策驗證）；`PlanChangedOutsideBounds` → `NeedsPreview`；任何終態不再接受確認 |

**執行任務**：

| 階段 | 接受事件 → 去向 |
|---|---|
| `Ready` | `PlanCompiled` → `Simulating`；`CompileFailed` → `FailedBeforeSignature` |
| `Simulating` | `SimulationPassed` → `AwaitingSignature`；`SimulationRejected` → `FailedBeforeSignature`；`SimulationChangedOutsideBounds` → `NeedsPreview` |
| `AwaitingSignature` | `IdentityMismatch` → `FailedBeforeSignature`；`SignatureReceived { sig, pubkey }` → 驗簽後 `Signed`；`SignerRejected`／`SignerUnavailable` → `FailedBeforeSignature` |
| `Signed` | `SubmitAccepted { signature }` → `Submitted`；`SubmitRejected`（明確 preflight／RPC 拒絕且未廣播）→ `FailedBeforeBroadcast`；`SubmitAmbiguous` → `SubmittedUnknown`；驗簽失敗已在事件前拒絕 |
| `Submitted` | `StatusConfirmed { slot }` → `Confirmed`；`StatusFailed` → `Failed`；`StatusAbsent`／`PollTimeout` → `SubmittedUnknown`；`DuplicateAccepted` → 留在 `Submitted` 並查 status |
| `SubmittedUnknown` | `StatusFound` → `Confirmed`／`Failed`；`ResendSameBytes`（Host 排程）→ `Submitted`；`ExpiredWithoutStatus` → `NotConfirmed`；`StatusAbsent` 留在 `SubmittedUnknown`；不允許 `SignAgain` 事件 |
| 終態 `Confirmed`／`Failed`／`FailedBeforeSignature`／`FailedBeforeBroadcast`／`NotConfirmed` | 無後續推進；新嘗試由新請求新狀態開始 |

**不變量**：同一執行狀態機只可接受一次 `SignatureReceived`（single-use）；`SubmittedUnknown`／`Signed` 不得再進入 `AwaitingSignature`／`Simulating`；任何 `SignAgain` 事件為缺格；所有狀態接受非本階段事件時保持原狀態並記錄契約錯誤（不寫金鑰、不送交易、不回顯輸入）。確認 digest 與 signer 公鑰在 `Confirmed` 後不可變。

### 6.5 終端確認與輸出

- 互動 TTY：先顯示完整 preview（雙語欄位可讀，精確值不截斷；JSON 模式把 prompt 放 stderr／獨立 stream），要求使用者輸入確認片語或 digest 後才進入簽名；不能預設 Enter／空白通過。
- 非互動／JSON：write 命令採兩階段：第一階段（preview）只讀鏈上狀態與 signer identity，輸出 preview JSON（含 digest）並結束，不簽名不送出；第二階段帶 `--confirm-digest <digest>` 執行，重新驗證 intent／bounds／digest 才簽名送出。stdout 只輸出一個 JSON 文件，prompt／錯誤在 stderr；錯誤時以非零 exit code 結束。
- 文字與 JSON 都由同一 `WriteReport` 投影；狀態、金額、簽名、slot、錯誤與下一步一致；無 ANSI 控制或終端寬度破壞精確值。

## 7　報告格式與安全錯誤

`WriteReport`（概念欄位，T1 定案 JSON schema 版本，建議沿用 `cli-output/v1` 的 command variant 或不破壞舊查詢的新版）：

| 欄位 | 內容 |
|---|---|
| `schemaVersion` / `command` / `operation` | 格式版本；`withdraw`／`stake`／`unstake`／`withdraw-unstaked` 等；產品類別 |
| `wallet` / `network` / `signerPublicKey` | 確認的目標 wallet（Base58）、`mainnet-beta`、signer 回傳公鑰（須相等） |
| `target` | product、vault／farm／strategy／market+reserve、mint、share mint、decimals、slot／snapshot |
| `amount` | base units 整數字串（u64／u128）＋ exact decimal 字串＋單位（shares／liquidity token）；`all` 時記實際計算值與 all 旗標 |
| `previewDigest` / `attempt` | 確認 digest；attempt 編號（重試新確認才遞增） |
| `status` | `preview`／`confirmed`／`failed`／`not_confirmed`／`unknown`／`refused`／`needs_preview` 等固定枚舉 |
| `signature` / `slot` / `confirmedAt` / `expiresAt` | 簽名（公開）、確認 slot／時間、blockhash 到期估計；未簽時缺省不造假 |
| `fee` / `rent` / `quote` | 估計與實際（已知才填）；bounds、單位、來源、未知原因 |
| `warnings` / `issues` / `nextAction` | 不可逆、cooldown、流動性、KTX／RPC 限制、未證項與明確下一步；錯誤用固定 `WriteErrorCode`，不回顯原始敏感輸入 |

安全錯誤碼（固定、可由測試斷言）：`UnsupportedOperation`、`UnsupportedNetwork`、`InvalidAmount`、`AmountOutOfBounds`、`InsufficientShares`、`TargetNotFound`、`TargetMismatch`、`SignerUnavailable`、`SignerIdentityMismatch`、`SignerDenied`、`WrongPassphrase`、`KeyUnreadable`、`KeyPermissionRejected`、`OpenSslUnavailable`、`OpenSslUnsupported`、`ConfirmationRequired`、`ConfirmationDigestMismatch`、`ConfirmationExpired`、`SimulationFailed`、`TransactionTooLarge`、`BlockhashExpired`、`SubmitRejected`、`SubmitUnknown`、`NotConfirmed`、`PrerequisiteFailed`。錯誤字串不可包含 passphrase、私鑰 hex／base58、原始 keypair JSON、未過濾 OpenSSL stderr 或敏感輸入原文。

## 8　測試與驗收策略

依 2026-12-16 董事長測試方法（已寫入 Vorago amendments 並記入長期記憶）：預設測試不能以 sleep／真時鐘／輪詢／真實逾時做正確性預言；真網路、真金鑰與主網只作獨立 opt-in 量測或手動驗證。各層證明：

| 位置 | 測試方法與預言來源 |
|---|---|
| data | 建構子拒絕（非法地址、負數／溢位金額、未知 enum、超長訊息）；序列化往返；`compile_fail` 防止內部型別外洩。 |
| components `write-transaction` | 以表格窮舉意圖驗證、確認 digest 變異（改目標／mint／金額／signer／bounds／政策版本／過期）、狀態機所有可達邊界與缺格（bounded exhaustive，合併行為等價狀態但保留失敗事件序列）、單次簽名與不重簽不變量；以 scripted 任務回覆驅動，virtual clock 不在狀態機內。 |
| plugins `solana-tx` | 交易序列化／反序列化向量（legacy/v0/ALT、canonical 排序、大小界限 1,232、短簽名、未知程式拒絕、account meta 驗證、digest）；以固定帳戶資料核對 program id／discriminator／帳戶順序／PDA。 |
| plugins 協議（kvault/farms/kliquidity/klend） | 錄製／合成帳戶資料回放＋手算向量；驗證帳戶 owner、market/reserve/vault/farm 關聯、user ATA／PDA、delegated farm unstake、user state 建立、refresh、cooldown 時間、金額 WAD／base-unit 轉換；故障注入（缺帳戶、壞 layout、錯誤 mint、RPC 錯誤、KTX 壞 shape／opaque 交易拒絕）。伺服器契約用錄製 fixture 與 manifest，不連網。 |
| plugins `signer-client` / `openssl-signer` | fake socket server 驗協議 frame、錯誤碼、逾時、惡意 frame、peer UID 檢查（平台可測時）；signer 測試在暫存目錄執行時生成 Ed25519 加密 PKCS#8 測試金鑰與隨機 passphrase（不進版本庫、不進 fixture），驗證加密／解密／錯誤 passphrase／權限拒絕／symlink 拒絕／零化路徑；簽名對 message 驗證；OpenSSL 不存在／版本探測失敗／子程序逾時以注入埠或替代執行檔模擬，fail closed。**不得使用真實金鑰、真實 passphrase、OS keychain、或提交任何私鑰向量。** |
| plugins `tx-submit` | 注入 `SolanaRpcTransport`，以腳本回覆測試 blockhash／simulate 成功與失敗／send accepted／duplicate／already processed／timeout／429／500／status processed/confirmed/finalized/error；重試由 Host 排程測試，確認只重送同一 bytes。 |
| plugins `terminal` | 文字與 JSON 同一 `WriteReport`／`Preview` 投影；確認輸入拒絕空白／錯誤 digest／非 TTY；敏感資料不出現在 stdout/stderr；每種狀態與錯誤碼的輸出。 |
| host `cli` | 表驅動順序、值傳遞、唯讀命令不初始化 signer／tx-submit；寫入命令完整離線流程（fake signer socket、scripted RPC、virtual clock、暫存 config／signer dir）；「CLI 不讀金鑰」邊界測試：cargo tree／binary symbol／source scan／fake request 無 key path／無秘密輸出；host signer 獨立程序整合測試（有 openssl 時執行，測試生 ephemeral key；缺 openssl 明確失敗不靜默跳過）。 |
| 全局 | 每個 PR 執行 `cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`；既有唯讀 R1–R8 與 contract/suite 全保持通過。 |

**主網與 opt-in 政策**：

- 預設 `cargo test` 完全不連網、不簽真交易、不讀取任何真實金鑰或 passphrase；CI 沒有真金私鑰。
- 可選 `#[ignore = "requires network; opt in ..."]` 主網 **模擬** smoke：使用者手動以 `KAMINO_RUN_MAINNET_SMOKE=1` 執行，只讀公開錢包與 RPC 建立未簽交易並 `simulateTransaction`（不簽名、不送出），不進 CI、不作發布門檻；只作觀察，不設價格／延遲 parity 門檻。
- 實際主網寫入（真簽名、真送出）不是自動化測試：只由使用者手動以自己 signer 執行、明確確認、建議先用小額或模擬驗證。CLI 不提供背景／排程自動送出；worker／agent 不得在測試或 CI 中執行。
- 主網寫入風險：私鑰外洩、passphrase 弱或被猜中、假 RPC／KTX 回應、錯誤目標／mint／金額、流動性或 cooldown 誤判、競價與 MEV、交易卡住／未知、重複交易、租金損耗、程式升級或 IDL 漂移、簽名器行程被同 UID 惡意程式操控。人為門檻：預設沒有 signer、必須明確提供 signer socket／啟動 signer、每次交易完整 preview + 二次確認、費用／租金／quote 上限、未知狀態不自動重簽、signer 端每次 passphrase 或使用者確認（依 §10 決策）。任何降低門檻（如 `--yes`、自動快取、背景簽名）須由董事長另行裁決，不在本計劃預設。

## 9　可組合性、局部保證與取捨

| 設計提案 | 另一條路與代價 | 局部保證／驗收證據 |
|---|---|---|
| CLI Host 與 Signer Host 分成兩個獨立執行檔與 Unix socket，簽名只在 Signer Host | 同行程插件較易實作但 CLI 記憶體持鑰；CLI 直接啟 openssl 子程序需 CLI 持金鑰路徑與 passphrase，難證不讀金鑰 | 相依樹／符號檢查 + 協議測試 + 行程邊界測試 + 權限檢查 → CLI 不讀金鑰；見 §5.4 |
| 確認綁定不可變意圖與 bounds，簽名綁定凍結交易 bytes | 綁定整筆未簽交易 digest 則每換 blockhash 都要重確認；只綁 intent 不檢查重建交易可能被調包 | 組件窮舉意圖／digest 變異；Execute 前重新驗證 plan 在 bounds 內；不在 bounds 內回 `NeedsPreview`；signer 只簽模擬後 bytes |
| 本地 canonical TransactionPlan 優先，KTX 僅解碼驗證後的 adapter | 只靠 KTX 實作快，但 opaque base64 不能證明內容／金額；KTX 不可用時無法運作 | 交易序列化向量 + plan golden + 解碼對照 + 未知程式拒絕；KTX adapter 與本地 plan 不符即拒絕 |
| 簽名後只重送同一 signed bytes，不明結果不重簽 | 自動重建新交易可減少失敗但可能雙重操作／增加風險 | tx-submit 與執行狀態機故障矩陣；`SignAgain` 為缺格；scripted RPC 證明 single signature、duplicate、timeout、expired 終態 |
| P0 先 Earn＋Farm，Liquidity/KLend P1 | 一次做全部 products 範圍大、LUT／DEX／KLend 帳戶與未證語意多，安全邊界未先驗收 | 每個產品獨立 plugin + 同一交易組件；P0 先驗收簽名／確認／冪等；P1 重用同一介面，不修改確認政策 |
| 測試用執行時產生的測試金鑰與 scripted 埠 | 把真金鑰或固定私鑰測試向量放進 fixture 方便，但違反秘密政策且可能被誤用 | 測試掃描確認 repo 無私鑰／passphrase；openssl 測試動態產生金鑰；預設測試零網路；opt-in 只模擬 |

**全局保證**（待實作驗證）：

1. 意圖／確認／簽名／送出邊界：任何未被確認界限覆蓋的交易內容變化都無法到達 signer；任何重送都不產生新 signature；任何未證實的鏈上結果都不標 confirmed。
2. 金鑰隔離：CLI／Host 的可執行檔與相依閉包不含 OpenSSL／金鑰解析；金鑰只在 Signer Host／其 OpenSSL 子程序；秘密不出現在設定、日誌、輸出或版本庫。
3. 五層分離：協議 plugin 只輸出 canonical plan，組件只做確認與執行政策，Host 只表驅動接線；更換簽名 provider（OpenSSL／硬體）或 RPC 來源不改變確認與冪等規則。
4. 唯讀零回歸：write 任務不進入唯讀命令表，binding store 不變；既有查詢測試與輸出合約保持。

## 10　待董事長決定與未決風險

1. **產品範圍**（§2.3）：A（P0 Earn withdraw + Farms stake/unstake/withdraw-unstaked；P1 Liquidity withdraw-all、KLend reserve withdraw，建議）／B（全納入首版）／C（首版只 Earn withdraw + stake）。成本與風險見 requirements.md。
2. **Signer 部署形態**（§5.3）：A 獨立本地 Signer Host + Unix socket（建議，可證明 CLI 不讀金鑰）／B in-process 插件（同一行程）／C CLI 直接啟 openssl 子程序。改變此項會改變威脅模型與可驗收邊界。
3. **Passphrase 提供／快取**（§5.2）：A 每次簽名由 Signer Host TTY／fd 輸入，不經 CLI、不快取（建議）／B 本地 signer agent 解鎖後快取於記憶體，設 idle timeout／lock／零化／C 外部憑證或硬體錢包。涉及便利性與記憶體暴露取捨，待董事長決定。
4. **硬體錢包**：是否 P0 起保留同一 signer protocol 的 provider 欄位與錯誤碼（只設計、不實作，建議），或完全延後；是否要求 P1/P2 實作 Ledger／Trezor 等。
5. **主網真實寫入門檻**：是否永遠只作手動、每次確認＋passphrase／簽名器端確認；是否允許小額自動化／背景 signer（本計劃建議不允許，保留為未來另行裁決）。是否在 P0 後段允許使用者手動小額真主網驗證（非 CI、非發布門檻），由董事長決定。

## 11　來源清單與檔案證據

- KTX OpenAPI：`https://api.kamino.finance/ktx/documentation/json`（本機查閱 `/tmp/kamino-research/ktx-openapi.json` 47 KB；4 類 action 各 transaction/instructions）。
- Public API OpenAPI：`https://api.kamino.finance/openapi/json?openapi=3.0.0`（`public-openapi.json` 676 KB）。
- 文件頁：`https://docs.kamino.com/build/developers/earn/operations/withdraw.md`、`.../liquidity/operations/withdraw.md`、`.../borrow/operations/withdraw.md`、`.../rewards/operations/stake.md`、`.../unstake.md`、`.../withdraw-unstaked.md`、`.../rewards/data/user-position.md`、`.../rewards/data/farm-state.md`、`.../curators/markets/withdrawal-queue.md`、`https://docs.kamino.com/learn/lend/withdrawing-assets.md`。
- 官方 SDK 原始碼（2026-12-18 clone 至 `/tmp/kamino-sdks` 查閱，不提交進 repo）：`klend-sdk/src/idl/kvault.json`、`klend.json`、`src/classes/vault.ts`、`farm_utils.ts`；`farms-sdk/src/idl/farms.json`、`src/Farms.ts`；`kliquidity-sdk/src/idl/kliquidity.json`、`src/Kamino.ts`；`kvault/libs/kvault-interface/examples/withdraw.rs`。
- 本機 OpenSSL 實測（4.1.1）：見 §2.1、§5.2；測試金鑰於 `/tmp` 生成後刪除，未寫入 repo 或記憶檔。
