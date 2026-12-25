# KLend 持倉管理架構設計

草案，基線 main `c9de91aa3f5dffababffa910d1e7bc53bd32000d`。需求及驗收原文以 [requirements.md](requirements.md) 全文為準，R1–R16 不減項。下文是架構提案，D1–D4 暫按 B／A／A／A，未獲董事長明示批准前不可開啟主網寫入。

> 讓 kamino agent plugin 新增支援對用戶抵押品的取出、存入；對債務的償還、額外借貸等基本的持倉管理操作。把任務拆小，逐步實作相關 CLI 工具之後，再由主任完成測試。要有 simulate-only 模式，並且交易預設帶 simulate，預設走公開 RPC。

## 1. 現況與改動邊界

在 TszKins-Mac-mini.local 的 `/Users/tszkinlai/kamino-agent-plugin` 唯一 main 工作樹唯讀核對。`plans/README.md` 已改，`plans/20261225T1140Z-position-management/{README,requirements,amendments}.md` 尚未追蹤，索引為 requirements-ready。主任落檔時同步包內 README、索引狀態與 UTC 時間，append-only 記錄決議、取代舊 draft 的範圍。兩個 approved 唯讀計劃不變。這是靜態審查，沒有建置、跑測試、連主網或簽送。

下文與 tasks 的路徑縮寫均相對 repo，花括號逐一展開。H = `crates/host/cli`，D = `crates/data/shared`，A = `crates/components/task-contract`，C = `crates/components/write-transaction`，K、S、X、F、U、J、Q 分別是 `crates/plugins/{klend,solana-tx,tx-submit,store,terminal,signer-client,rpc}`。I = `vendor/klend/libs/klend-interface/src`，P = `vendor/klend/programs/klend/src`，L = `P/lending_market/lending_operations.rs`，R = `P/state/reserve.rs`，O = `P/state/obligation.rs`。

* `plans/20261218T1825Z-withdraw-stake-transactions/architecture.md` 第 497、527 行、根 README 第 118 行、`docs/signing/{README.md:23,limits.md:26}` 都寫 P0 無真送出。實際 `H/src/main.rs` 的兩個 collateral 命令會調 `RealTaskRunner::live → Host::run_write`。`H/src/host/write.rs:329–375,587–723,756–987` 放行 mainnet-beta、先取 signer、允許單 digest 或 TTY 確認、確認後才模擬簽送。`H/src/host/tasks.rs:96–152,444–537` 接真傳輸與 signer。故有送出路徑，沒有可靠的 P0 禁令。沒有證據顯示曾成功成交。
* `H/src/host/mod.rs` 已有公開預設 RPC、300 秒、3 次狀態查詢與 2 次重送設定。`H/src/host/{tasks,rpc}.rs` 分開讀取與交易 transport，`live_with_sources` 仍會建真 write transport，`with_write_rpc_url` 可令兩路不同。`write.rs:720–731` 用本程序啟動時間及嚴格大於判過期，`C/src/digest.rs` v1 不綁原到期，`write.rs:866–885` 取 Option fee 後沒有在簽前強制合限。
* `X/src/rpc.rs:232–243` 模擬只傳 message，`:277` 費用查詢才應如此。`S/src/compile.rs:19–30` 只識兩個主操作，`S/src/sign.rs` 已本機 verify_strict。`K/src/{collateral,layout,fixed}.rs` 有選倉、PDA、定點與存提款，明示 obligation 會直接載入，舊 snapshot 缺借款費、限額等欄。`C/src/intent.rs` 手列指令摘要不足以還原實際計劃。
* `D/src/write.rs` 只有兩種 WriteOperation，TransactionPlan 綁 CollateralQuote。`U/src/render/write.rs` 的 tx-preview/v1 無 status，tx-output/v1 另列結果。`H/tests/write_acceptance.rs:2249,2991` 還要求 TTY 簽名或無 signer 拒絕，須遷移。`H/tests/mainnet_smoke.rs:371` 的手動 builder 不能證明四條 CLI 通路。

## 2. 四元、五層及權限

物件是已驗證輸入、完整快照、計劃、報價、確認紀錄與收據。操作是私有的單位轉換、定點計算、帳戶核對、編碼與比較。任務各自推進選倉、報價、確認、模擬、簽送與追蹤。Actor 是每次命令的 Host，唯一持有本次流程、資源與共享寫入權，按任務答案查表推進。

| 層 | 擁有的資料與決策 | 邊界 |
|---|---|---|
| `crates/kernel/form` | 沿用 data!、machine!、validate_machine | 不加 KLend 名稱或具體狀態 |
| D | 新 `src/position.rs` 的值域、不可變輸入、結果、私有欄位與受檢建構。重用 AccountId、AmountSpec、InstructionPlan、UnsignedMessage、SignedTransaction 等 | 不放風險判斷、時鐘、I/O。反序列化也須重新建構 |
| A、C | A 的 `src/contracts.rs` 只宣告 task kind、I/O、authority。C 的 PositionTask 根據任務答案決定模式、允許的建立、費用與風險界限、確認及簽送狀態 | 只依 kernel、data、task-contract，無具體 plugin、檔案或網路 |
| plugins | K 解碼、刷新、精算與產生指令。Q 處理讀 RPC。S 編譯及驗簽。X 封裝 RPC 與提交結果。F 管理本地紀錄。J 只操作 sign socket。U 處理 CLI 文法與輸出 | 只依 kernel、data 及既有可用的 A 宣告。不同 plugin 的實例只在 Host 接合，K 仍只依 kernel/data 的內部 crates |
| H | `src/main.rs` 收集 argv/env。`src/host` 注入時鐘、nonce、transport、store、signer、sleeper，持有單一執行上下文。以 task 事件切換，恰好一次輸出，所有出口釋放資源 | 不直呼 quote、digest、wire、判斷 helper，不讀密鑰，不在 machine! 放 retry、poll 或時間。有限嘗試與退避在表外執行器，結果作離散事件 |

採用一套 v2 持倉模型，避免把借款偽裝成 collateral。原 v1 限既有資料與舊向量，CLI 不並行提供兩條簽送路。共用原 `InstructionKind` 加 RepayV2、BorrowV2，與 S 的 exhaustive match 同一 PR。新增 `PositionPlan` 使用有序 InstructionPlan，下沉 S 私有共用編譯核心，v1/v2 分別投影必要欄位。原 binding 的 StoreBindingTask 仍獨佔 HostExclusiveSharedWrite，確認紀錄獨立命名空間，以單一 Host 專用 PreviewStoreTask 和獨立 HostExclusivePreviewWrite 權限執行 CAS，絕不用 binding 載荷。SignMessageTask、SubmitTransactionTask 保留既有獨立授權。禁止把寫入標成 ReadOnly。

每個新對外項限任務、session、輸入、事件、結果與必要宣告。外部路徑及簽章逐項加到同 crate `tests/public_surface.rs`，保留 compile_fail、負例與依賴掃描。私有模組、`pub(super)` 或更窄可見性。擴充 H 的 boundaries 覆蓋寫入 crates 與兩種互斥的本地寫入權，禁止放寬原斷言、glob 匯出或測試專用公開旁門。

## 3. 共用契約

* `PositionRequest` 含 scope、wallet?、market、obligation?、reserve、`Action = Deposit(LiquidityN) | Withdraw(CollateralN | All) | Repay(LiquidityCap) | Borrow(NetLiquidityN)`，`Mode = Simulate | Execute(Digest32)`。Text/Json 獨立。先按 ASCII 數字逐位 checked 解析 1…18446744073709551614，禁止正負號、浮點、指數、溢位、錯單位、缺量及互斥或重複授權旗標。只允許提取用 --all。不用 0 表示缺值。
* `PositionSnapshot` 含 chain context、完整性證據、帳戶及鏈上時間。K 私有 VerifiedPosition 持有驗過的帳戶關聯。`PositionPlan` 含 resolution、payer、唯一 signer、程式與有序 metas/data、建戶/租金、收付、quote、risk、policy。Quote 分 Deposit、Withdraw、Repay、Borrow，揭露實際數量、上下界、目標前後餘額和債務、費用分拆。`SimulationReceipt` 綁 message digest、slot、結果和必要的模擬帳戶差額。`PreviewRecord` 含版本、canonical payload、digest、時限與一次性狀態。`PositionReport` 是兩種顯示的唯一來源。
* 無模式與 `--simulate-only` 同一路徑，連 TTY 都不詢問，忽略 signer 設定，不開 socket。唯一執行文法是原命令加 `--execute --confirm-digest <64 hex>`，大小寫 hex 解成同一 32 bytes。單旗標、混用、--yes、跳過模擬、stdin 或環境替代授權一律無效。合法執行請求在未授權版回 ExecutionDisabled，exit 1，零 signer、零送出。命令 help 明示 RPC 可見地址與意圖。唯讀 parse、bind/view/show/unbind/clear/query 不變。
* Host 取輸入，解析任務依 `--rpc-url`、`KAMINO_RPC_URL`、`https://api.mainnet-beta.solana.com` 順序各 trim，空白跳過，首個非空須真正解析為 http(s) 且有 host，禁止片段、內嵌帳密和重新導向。不得記錄含憑證的 URL。只認 mainnet-beta，其他網路在 I/O 前拒絕。建議交易入口另核對 getGenesisHash 與固定主網值，隔離測試回固定向量。兩種 transport 共用同一不可變端點，帳戶、oracle、費用、租金、餘額、blockhash、模擬、送出、狀態都不可切換。Portfolio/Metrics 只供 query。429、逾時可在同端點有限重試冪等讀，無法證實即回可重試原因。
* 優先沿用 WriteErrorCode，新增 PositionError 以具名 variant 包裝舊碼並補 ExecutionDisabled、InvalidRpcUrl、SnapshotIncomplete、UnsupportedConfiguration、PriceInvalid、NoDebt、RepayExceedsDebt、RepayCapExceeded、BorrowTooSmall、BorrowLimitExceeded、BorrowDisabled、FeeUnavailable、FeeExceeded、PreviewUnavailable、PreviewConsumed、InvalidSignature 等。回應給固定 code、stage、retryable、nextAction。不可把錯誤原文、RPC body、log、socket 路徑、密鑰或完整簽名交易寫到輸出、日誌或 fixtures。

## 4. 完整選倉與 KLend 證據

`--wallet` 優先，否則只讀 scope binding。即使指定 obligation 也驗證完整掃描與該項成員資格。getProgramAccounts 以 KLend program、discriminator、owner、market 篩選，withContext、base64、confirmed。驗頁尾、slot、重複或中斷 cursor、解碼及每筆 owner/market。有一筆沿用，多筆必選，明示不存在拒絕。只有零筆完整且未指定的存入可原子建 Vanilla，tag=id=0，兩 seed 為 default，依 I/pda.rs 驗 obligation 及 user_meta PDA、佔用與既有 metadata，必要時 initUserMetadata 再 initObligation。不能把 RPC 缺資料當零筆。

以掃描 slot 作下限，對選中 obligation、market、全部非空 deposit/borrow reserves、目標、oracle、mint、ATA、vault、referrer 狀態及必要 clock 取一致快照。建議用 confirmed getMultipleAccounts 配 minContextSlot，重核其引用集合和掃描的選擇。minContextSlot 本身不保證同 slot，無法同批讀或證明相容則重取或拒絕。K 依 I/state 與 P/state 的版本、長度、owner、discriminator、PDA、mint decimals、token program、initialized/frozen、金額及控制權逐一驗證。禁止替代錢包、第三方代還或收款，來源必須已有本人 ATA。提款與借款缺目的 ATA 方可按實際帳戶長度取得租金並同筆建戶。拒絕需額外簽名、無法精算的 transfer fee/hook、未支援 Token-2022 extension、farm、權限或配置。對照 P/lending_market/lending_checks.rs:59,362 及各 handler，按操作區分抵押 farm 和債務 farm。

### 4.1 共同交易骨架

I/helpers/{deposit,withdraw,repay,borrow,common}.rs、I/instructions/{refresh,repay,borrow}.rs、I/{pda,util,discriminators}.rs 及 P/handlers/handler_{refresh_reserve,refresh_obligation,repay_obligation_liquidity,borrow_obligation_liquidity}.rs 為逐欄證據。程式固定 `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD`。單筆 v0，ComputeBudget → 必要初始化／ATA → 依存款再借款陣列先後去重刷新其他 reserve → 目標 reserve 一次 → refreshObligation → 唯一 V2 主指令。遺漏 reserve 即拒絕，不能沿用 helper 遇缺即略過的行為。無未驗證 ALT、額外 instruction、opaque KTX 或拆單。含簽章的交易 ≤ 1232 bytes。

下列 S 為 instruction 唯讀 signer，W 可寫，未註明唯讀。owner 作 fee payer 在 message 會提升可寫。空 optional 保留 KLend ID 唯讀佔位，不刪格。authority、supply、fee、referrer 依 `lma + market`、`reserve_liq_supply + reserve`、`fee_receiver + reserve`、`referrer_acc + referrer + reserve` 派生並交叉核對。

* refreshReserve 為 reserve W、market、Pyth、Switchboard price、Switchboard TWAP、Scope。refreshObligation 為 market、obligation W，尾隨原存款序 W、原借款序 W，這裡不可去重。有 referrer 時每筆既有借款各一個 referrer token state W，protocol_take_rate_pct > 0 者先依借款順序，其餘依序補尾。市場 referral 費開啟時才按規則消耗。首借目標只加 refreshReserve，不捏造原有借款。
* repay 主指令依序為 owner S、obligation W、market、repay reserve W、liquidity mint、supply vault W、本人來源 ATA W、liquidity token program、instructions sysvar、farm user?、farm reserve?、market authority、Farms program，最後附全部 deposit reserves W。資料為 `74aed54cb435d290` 加 N 的 u64 LE。
* borrow 主指令依序為 owner S、obligation W、market、market authority、borrow reserve W、liquidity mint、supply vault W、fee vault W、本人目的 ATA W、目標 referrer token state? W、liquidity token program、instructions sysvar、farm user?、farm reserve?、Farms program，最後附全部 deposit reserves W。資料為 `a1808ff5abc7c206` 加 N 的 u64 LE。若有 referrer 必驗目標 PDA 與內容，缺失或須未支援初始化則拒絕。兩個 discriminator 均按 I/discriminators.rs:190–198 的 global 名稱獨立核過。farm 兩格在支援子集均為空。

### 4.2 精算、健康與四項差異

* P/utils/fraction.rs:2,195 使用 U68F60，記 B = 2^60。沿用 K/src/fixed.rs 的寬整數並對齊 vendor 每一步的捨入及溢位域。R:676 先按實際 slot 差、利用率曲線、利率與費用更新 reserve，再按 O:904,956、L:1729 逐筆 `debt_sf = floor(old_sf × new_cumulative_bsf / old_cumulative_bsf)`。累計因子是多 limb 整數，分母零、倒退、縮放或溢位異常均拒絕。不能用舊 obligation 合計或近似年利率代替。有效價格依各 oracle、age、TWAP、狀態位及鏈上時間驗證。需要模擬返回的 refreshed reserve、obligation、ATA、vault 時列入 accounts 請求，核對同一次模擬的實際變化。必要證據缺失或有差異就不產生確認，不以 err=null 取代驗證。
* R:267,1370、L:1589,1729,1899–1980、O:335。用 exchange rate 將 cToken 轉為未截成整數的 underlying，再按 price 與 10^decimals 換算。記 V 為全倉存款市值，D0 為未加權債務，D 為各筆乘 borrow factor 後的總和（有效 elevation group 內 factor=1），A 為各抵押乘適用 max LTV 的和與 market.global_allowed_borrow_value 的較小值，U 為各抵押乘 liquidation threshold 的和。取 group 對應參數並驗 group debt reserve、抵押數和組內外限額。LTV=D/V，另列 rawLtv=D0/V、health=U/D、可借市值=max(A−D,0)。前後各算一次，分母零列 null 和 noDebt/empty 原因。比較用 vendor 定點原值，JSON 以精確十進位字串或分子/分母字串表示。風險增加操作必須滿足適用額度，不能把加槓桿的門檻一概套到降債操作。
* 存入沿用 I/helpers/deposit.rs 的 deposit_to_obligation。R:526–551,1598–1623,1714，按 total_supply 扣協議與推薦費後的匯率算 cToken 向下，再反算實扣向上，0 < 實扣 ≤ N，來源足額。驗 deposit limit、可作抵押、elevation、最大抵押數與 L:4209。新倉租金分列 metadata、obligation，確認前不能報已建立。
* 提取沿用 I/helpers/withdraw.rs 的綜合 V2。--all 固定為當次該 reserve 的完整 cToken 數量，指令填實數。L:482–543 的 MAX 在有債時會縮成最大安全量，禁止使用。超存量、0 產出、排隊、可用量或 withdrawal cap 不足即拒絕。到帳向下，按 MaxLtv 的 max_withdraw_value 與向上取 withdrawal ratio 檢查，再按 L:4250 驗殘值、原債 < 剩餘資產與非零 LTV 嚴格低於新清算 LTV。最後一筆無債全取警告可能關倉，確認前不聲稱已關。
* 還款依 R:980、L:734–819,4162,4510、O:1056–1110 及 handler_repay_obligation_liquidity.rs:81–108。限既有同 reserve 正債 d。提案將「可償額」定為 ceil(d) 個可轉帳最小單位，N > ceil(d) 在本地拒絕。settle = min(N,d)，base = ceil(settle)，penalty = ceil(settle × vendor 提前還款率)，實扣 = base + penalty，餘債 = d − settle。罰率按剩餘期限利息及設定比例，無適用期限則 0。若實扣 > N、超餘額、尾債低於 min_net_value、LTV 惡化、orders 或 group 不合法即拒絕，不代調 N。固定期限有不可界定附加扣款風險時拒絕。無借款、建倉、建來源 ATA 或結清保證。d=100，40→60，100→0，101 拒絕。d=100.25，100→0.25（須達最低殘值），101 實扣 101→0，102 拒絕。repay 在 L:4162 的同 slot 要求用 NONE 價格旗標，產品預覽若不能提供可信風險仍須拒絕，理由標明資料不足。
* 借款依 handler_borrow_obligation_liquidity.rs:48,75–161、R:834,921–978,2317–2403、L:176–312,1451,4101,4453。既有本人且 V>0，D3 A 允許首次新增 debt slot，須有空位。追加須核到期與原債。固定 Exact(N)，不可 AtMost 或 AllAvailable。origination_fee_sf 為 B 縮放費率。零費率費用 0，否則 f=max(N × rate,1) 依 Exclusive 計，f≥N 拒絕，總費 g=vendor to_round(f)。有合法 referrer 且費率非零時 10000 bps 全取 g，其餘 floor(f × Fraction::from_bps(bps))，無則 0。協議收 g−ref，新增債 N+g，本人 ATA 淨增 N，不能再加一次推薦費。如 N=100、rate=1/32、referral=5000 bps，有 referrer 則 f=3.125、g=3、ref=1、協議=2、增債=103。另測最小 1、半整、100% 與零費。
* 借款按含費總額檢查剩餘 borrow limit、可用 liquidity（R:312,327,487，扣 queued）、debt withdrawal cap、組內外 trackers、若非零的 utilization 上限（達到即拒絕）、market 禁借、ALL_CHECKS、obsolete、deleveraging、到期、permission、同組與最低淨值。新增加權市值 ≤ 可借市值，借後 D0 < V、借後 LTV 不可大於 unhealthy LTV。不同操作的等號依各自 vendor 分支。未完整支援的限制要具名拒絕。

## 5. 模擬、確認與簽送狀態

1. `Parsed → Permitted → Resolved → Planned → Compiled → Simulated`。Simulate 路徑只注入讀取、模擬與本機保存權，不取得 Sign/Send/Status。付款者及預期 signer 都取 wallet。編譯前核 program、discriminator、args、帳戶順序與權限，解碼後對應回原 plan，拒絕額外 signer、未知 LUT 或指令。getLatestBlockhash 取得 hash、lastValidBlockHeight。getFeeForMessage 只傳同一 v0 message。驗 getBalance 足付網路費與新增租金，getMinimumBalanceForRentExemption 按實際帳戶逐筆查，checked 合計。網路費 ≤ 5000，租金 ≤ 10000000 lamports。借款費獨立以 mint 最小單位列並限於原核准值。
2. simulateTransaction 傳 base64(短向量簽名數 1 || 64 個零 byte || 完整 v0 message)，confirmed，sigVerify=false，replaceRecentBlockhash=false。HTTP/RPC、id、context.slot、value、明示 err=null、所需帳戶資料、程式結果及界限全合格才成功。模擬失敗、回應殘缺、時限或費用不明均不可簽。成功後保存原預覽再輸出 simulated、submitted=false、signature=null 並結束。若純本地保存失敗，仍回已模擬結果與 PreviewUnavailable 警告、無 digest，提示修復後重跑，執行必拒絕。
3. **跨程序**。Host 注入 issuedAt、隨機唯一 nonce 與 expiresAt=issuedAt+300000 ms，C 用既有 sha2 計算 `kamino-write-confirmation/v2` 的 SHA-256。固定欄序、欄名與值長度前綴、整數固定寬度大端、地址原 bytes、optional 標記及有序陣列計數，不 hash 顯示 JSON。綁 policy/version、時限與 nonce、scope/網路、操作、wallet/expected signer/payer、market、明示選倉和實際 obligation 或 Vanilla 建立詳情、reserve、mints/decimals、token programs、數量與單位（含 all 及解出實數）、收付/費用/租金帳戶、建戶、每個 program/meta/flags/data、報價、協議費拆分、風險值和上下界、費租上限。模式是模擬轉執行，輸出格式、RPC 憑證、request id、觀察 slot、blockhash 不作授權欄位。P0 綁定的報價及風險欄位精確相等，費租實測另驗上限及原計劃。利息或價格變化可能令確認頻繁失效，不得靜默放寬。
4. F 在 LocalStore 根下獨立 `position-previews/v2/<digest>.json`，只接受正規化 hex，owner-only 目錄 0700、檔 0600，拒絕 symlink、錯 owner、異常大小和未知版本。跨程序鎖、exclusive create、同目錄 temp + fsync + atomic rename + 目錄同步，按 revision CAS。只存重算必要的公開欄位、狀態及可查簽章，無私密資料或完整交易。過期可回收，結果未知的簽章須保留供核查。digest 是內容識別，不能代替 signer 或防範惡意同 UID。
5. `Execute → LoadOriginal → ValidateOriginal → Replan → Resimulate → ReadyToSign`。先驗發行政策和原紀錄，重算原 digest 與輸入逐 byte 相等、`issuedAt ≤ now < expiresAt`，滿 300 秒即過期，拒絕倒時、缺失、已用或損壞。相同 scope 重新選地址、完整掃描、刷新及重建，套用原 nonce/時限重算，不重設 TTL、不沿用舊交易。重驗所有界限與身份。執行才用 `--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET`，Unix sign socket GetIdentity 核 protocol、provider、network、ready、Ed25519 公鑰=wallet。每次 execute 都必須重模擬，即使 blockhash 未變。新 blockhash 必須重編譯、重估費與重模擬，簽前高度超限只允許有限次回到重建。核對最後一次通過的 message bytes、預覽時效和高度後，以 CAS 從 Available 轉 Claimed，鎖內重查期限，僅勝者可進一步，最終簽名前再檢。失敗或中斷不自動解除 claim。
6. `Claimed → SignedVerified → Frozen → Submitted → Confirmed | Failed | Unknown`。只送一次 SignMessage，內容是最後模擬的精確 message，剔除占位簽名。J 核回應關聯，S 對相同 bytes、payer、唯一 signer 做本機嚴格 Ed25519 驗簽。驗過才組裝並凍結，廣播前持久記錄 signature 作查詢依據。若寫入失敗、超時限、簽後高度未知或 > lastValidBlockHeight，零送出，不換 hash、不重簽。任何階段拒絕都不能跳到後續效果。
7. sendTransaction 使用 base64 signed bytes、skipPreflight=false、preflightCommitment=confirmed、maxRetries=0。回傳 signature 須等於本地簽章。已接受、重複、逾時或可能已送達都依本地簽章查 getSignatureStatuses，必要時 searchTransactionHistory。只在已知未過期且仍未查到時有限重送同一 bytes，初送外最多兩次，全程同一 frozen handle，禁止 transport 隱式重試。processed 只查不重送。confirmed/finalized 且 err=null 才成交。確定鏈上錯誤為 failed，明確拒送且無先前不確定傳輸為 rejected。回應矛盾、已廣播後過期、查無或耗盡仍無定論為 unknown，保留本地 signature，提示先查再決定，禁止自動重簽。首次可能已送達後的錯誤不得降為「未送」。所有 terminal 對亂序、重複事件拒絕產生新效果，未覆蓋轉移為 ContractViolation。

## 6. 投影、遷移與失敗處理

單份 `tx-output/v2`，text/JSON 由相同封存結果產生。必有 schemaVersion、policyVersion、command、mode、status、submitted、signature、network、wallet、expectedSigner、market、obligation/action、reserve、mint、amount/unit、accounts、quote、fees、rent、risk、simulation、warnings、confirmationDigest、expiresAt、error、nextAction。未知欄位 null 並有原因，金額、比率、時戳與大整數用精確字串，submitted=false 代表未發出、true 代表已受理、null 代表送達未明。status 為 simulated、confirmed 時 exit 0，refused、simulation_failed、needs_preview、failed、rejected、unknown 時 exit 1，語法錯只 stderr 且 exit 2。不輸出偽造的零地址、原始 RPC 或第二份提示。只有可用的新預覽給 actionable digest。

遷移節錄（非完整 payload）：

```json
{"schemaVersion":"tx-preview/v1"}
```

改讀

```json
{"schemaVersion":"tx-output/v2","mode":"simulate","status":"simulated","submitted":false,"signature":null,"command":"repay","amount":{"unit":"liquidity-base-units","value":"40"},"quote":{"debtBefore":"100","debit":"40","debtAfter":"60"}}
```

舊腳本移除 TTY 和單 digest 流程，拒用 v1 digest。先以原參數執行，確認 v2 simulated、金額、費用、風險及有效到期，再由持有人明示加兩旗標重跑。只有 status=confirmed 可入帳。unknown 先查 signature。唯讀 cli-output/v1 不變。

**停止清單**。模式／政策、網路與端點、選倉完整性、權屬及帳戶關係、解碼版號、緊急停用、stale／無有效價格、缺 refresh／必要權限、未支援配置、金額及精度、費用與風險、超長交易、模擬結果、紀錄與時效、簽章與送出證據均逐層驗證。可恢復讀取問題提示同端點重試，資料變動要求重新預覽，錯誤輸入提示修正，執行結果不明只提示核查。不得以「失敗」掩蓋可能已成交。

## 7. 決策、限制與可組合性

選用本地 canonical V2、獨立 signer、一次性本機確認與同一端點，取代只看摘要放行、舊 TTY、外部 opaque builder、雙 RPC fallback。代價是須維護 vendor 向量、需同一可信本機資料目錄、可用性受公開 RPC 及價格變動影響。離線通過不能證明 RPC 誠實、部署與 vendor 一致或未來成交。V2 借還主指令只有 N，無通用鏈上費率、LTV 或時間上限，模擬到成交間遇程式升級、配置、預言機、利息和並行操作仍有差異風險。D1 B 批准須明知此限制。如要求成交時絕對保證，現有指令不足，未證即不開放相應真送，需另案鏈上原子保護。

不做一般 reserve 存贖、按 underlying 提取、repay --all、借款自動建倉、最大借款、代還、任意收款、Vault/Earn、Multiply、Farms、流動性池、swap、批次、排程策略、硬體 signer、新 Agent Skill 或真金鑰測試。不更動 vendor、已批准的 query/binding 行為與 Signer Host 控制協議。

| 全局性質 | 局部保證與接線證據 |
|---|---|
| 模擬不簽不送 | 模式文法唯一，C 模擬終態無 Sign/Send/Status，H 不注入相應能力，TTY、管線及錯 socket spy 均為零 |
| 只送核准的交易 | K 向量證明帳戶和金額，S 解碼回計劃，X 解出同一 message，C 比對原紀錄及最新 receipt，F 單勝 CAS，J 一次簽、S 驗同 bytes，H 依序傳值 |
| 重送不重複授權 | 一份 claimed 紀錄、一份 Frozen，狀態機無回簽邊，X 軌跡最多三次相同 bytes，unknown 有 signature |
| 不混用端點或寫 binding | H 同端點注入 Q/X，transport 攔截所有 URL。獨立 store authority 與檔案路徑，binding 前後 bytes 相同 |
| 不誤報成交 | 狀態解析真值表、終態投影與退出碼逐一比對，缺欄或 processed 永不 confirmed |

每個局部保證都要有反例，包括欄位變造、帳戶交換、過期相等、第二次 CAS、錯誤簽章、跨端點、缺確認狀態。缺任一局部或接線證據標「未證」，E2E 或重播次數不能補足。測試採獨立 vendor 數值與 bytes、表格全格和有界可達路徑、scripted transport、假時鐘與 sleeper、隔離 temp store 及執行期測試 signer。禁止預設網路、真金鑰、keychain、sleep 計時預言。

## 8. 需求、工程與驗收對照

路徑依第 1 節。測試名指該 crate 的 `tests/<名稱>.rs`，`position_cli` 含 H/tests/position_cases 各操作。T20 全部獨立重跑。

| R | T | 核心檔案 | 必要證據 |
|---|---|---|---|
| R1 | 03,06,11,12,17 | Q/src/position_read.rs、K/src/collateral/snapshot.rs、H/src/host/position.rs | position_core、position_cli 驗多倉、零倉、明示錯倉、binding 不變 |
| R2 | 11,13,17 | K/src/position_deposit.rs | position_deposit、position_cli，既有／新倉、PDA、實扣與租金 |
| R3 | 11,14,17 | K/src/position_withdraw.rs | position_withdraw、position_cli，全取不縮量、關倉及健康 |
| R4 | 11,15,17 | K/src/position_repay.rs | position_repay、position_cli，尾差、超償、罰金、無借款指令 |
| R5 | 11,16,17 | K/src/position_borrow.rs | position_borrow、position_cli，首借／加借、淨收、費、風險 |
| R6 | 02,04,17 | D/src/position.rs、U/src/position_input.rs | position_data、U/position_cli、position_modes，合法域與資金分測 |
| R7 | 01,05,12,17 | H/src/{main,position_cli,host/position}.rs | legacy_write_lock、position_flow、H/position_cli，實際模擬且無 signer/prompt/send/status |
| R8 | 01,04,10,17,18 | U/src/position_input.rs、C/src/position_policy.rs、H/src/host/tasks/authorization.rs | position_modes、position_execute，錯配 2、政策拒絕 1 |
| R9 | 04,06,08,12,17 | H/src/host/{rpc,position_io}.rs、X/src/rpc.rs | position_endpoint、position_rpc、acceptance、wiring，全程一個 URL |
| R10 | 05,07,08,17 | S/src/{compile,position}.rs、X/src/rpc.rs | position_codec、position_rpc、position_cli，獨立解包及缺欄注入 |
| R11 | 09,10,12,18 | F/src/preview.rs、C/src/position_digest.rs | preview_store、position_machine、position_replay，原 TTL、變造及競爭 |
| R12 | 07,08,10,18 | J/src/client.rs、S/src/sign.rs、H/src/host/tasks/execution.rs | position_execute、signer_client、write_boundaries，逐 byte 同一性及費用 |
| R13 | 08,09,10,18 | X/src/{rpc,position}.rs、C/src/position_execution.rs | position_tracking、position_replay，已簽只查／同包重送、未知可查 |
| R14 | 06,07,11,13–17 | K/src/collateral/{snapshot,refresh}.rs、K/src/position_risk.rs、S/src/compile.rs | position_core、四操作、position_codec 的負例與零簽送 |
| R15 | 02,04,10,17–19 | U/src/position_output.rs、contracts/position/tx-output-v2.schema.json | write_projection、position_cli、position_execute、position_docs、signer_boundary_audit |
| R16 | 05,17–20 | H/tests/{write_acceptance,write_wiring,mainnet_smoke,position_*}.rs | 逐 R 驗收表、外連與真簽送計數為零、分離 smoke |

**Verify**。以下是完成各任務後的驗收命令，新增 target 在基線尚不存在。於 repo 根目錄、預置依賴且 OS 禁外連的隔離環境執行，Cargo --offline 只限制 Cargo 自身。

```sh
git rev-parse HEAD
git status --short --branch
cargo fmt --all -- --check
cargo check --locked --offline --workspace --all-targets
cargo test --locked --offline --workspace --all-targets
cargo test --locked --offline --workspace --doc
cargo test --locked --offline -p kamino-agent-host --test boundaries --test public_surface --test write_boundaries --test signer_boundary_audit
cargo test --locked --offline -p kamino-agent-host --test acceptance --test wiring --test contract_suite --test write_acceptance --test write_wiring
cargo test --locked --offline -p kamino-agent-host --test position_modes --test position_cli --test position_execute --test position_replay --test position_tracking
cargo tree --locked --offline -p kamino-agent-host --edges normal
```

唯一另列的可選觀察。只可由人員在有意連主網時手動執行，無簽名，不屬上述離線驗收。

```sh
KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p kamino-agent-host --test mainnet_smoke -- --ignored --exact mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing --nocapture
```
