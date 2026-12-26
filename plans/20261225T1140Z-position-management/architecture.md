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

## 9. 交付行為與已核實的範圍

一次讀齊這個持倉的抵押與債務，從同一份 Scope 價格表讀四筆報價。Scope 負責把資料讀對，KLend 負責判斷報價可否用於這筆操作，PositionTask 決定可否進入下一步。凡倉內任何一側或新增目標依賴 Scope，最多只做一次無簽模擬，絕不產生可執行確認。其他原已批准的執行範圍維持原限制。

成功分三項報告。第一項是兩個 reserve 能否從實際同批資料解出各自有效價格。第二項是四個合法案例能否經正式命令各完成一次無簽模擬。第三項是原錢包、原目標、原數量的四次當期結果。任何早拒或模擬錯誤均不能填入成功欄。

**A 的界線。** 只支援本倉實證的單段 Scope spot 與單段 TWAP，已有 Pyth 路徑照舊。未驗多段、其他未支援來源與同一 reserve 混配維持拒絕。不新增 Farm 支援、刷新舊倉的例外、替用戶換資產、預言機更新指令或真交易。新插件多出一個 crate、一個任務和兩段接線測試，換取可獨立驗證的格式邊界。未來改 Scope 格式只換插件與對應向量。若需撤回，停用此能力並具名拒絕，保留真批次、風險與禁送保護。無新宏觀選項待決。

### 9.1 公開證據及校正

主任已於 2026-12-26 完成一次唯讀採集，來源在辦公廳主任 memory/2026-12-26-scope-capture/。本輪由架構設計司離線覆核，未重連網。以 independent-exploration-capture.json 最末 exchanges 的 getMultipleAccounts 請求地址及原始回覆為準，21 筆與 batch.accounts 順序、owner、executable、lamports、base64、SHA-256 逐一一致。原檔 SHA-256 為 3af1bfbe6f86ae18947fc61a4b483fbb37126425b85b66d7641be8071c92536e，scope-types-and-feed-decode.json 為 d23ccb08e8d5596e09d853dd51a7b6a36b105ab629810b4538157315aa9aa50b。原件不變，校正值單列，勿將摘要反灌測試。

- mainnet-beta，confirmed。S=485943884，探索最高槽=F=485943898，單一 GMA 的 minContextSlot=485943898，B=485943898，差 14 slots。明選無 T。Clock 40 bytes，offset 0 的 u64 slot=B，offset 32 的 i64 Unix 秒為 **1798233425**。預讀 getBlockTime=1798233422 和訊息摘要 1798233423 均不可採用。
- wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r，market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF，obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh。存 USDC D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59，借 cbBTC 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK。共同 feed 3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH。
- K/src/layout.rs:49–68、105、197–206、614、658、831、859–867。offset 含 discriminator。obligation stale=1，offset 28 的 u32 為 1796440665，首筆債務 offset 1296 完整 u128 為 1511607529512508577549771。兩 reserve stale=0，offset 4864 單一 byte 的 emergency mode 均為 0。offset 5096 的 u64 spot 上限為 180、120 秒。reservesDecoded、obligationDecoded 和 capture-summary.json 若干衍生欄位有誤，不能作預期值。
- 兩 reserve 均有 collateral farm。本次 USDC ATA 餘額 100 單位、cbBTC ATA 0，原存入請求 1000 超過 USDC 餘額，原還款指定 USDC 並無相應債務。K/src/collateral/snapshot.rs:303–305、379–390、1049–1058 的 stale 和 Farm 檢查仍在，另見 K/src/position_repay.rs:489–492、V/utils/refresh_ix_utils.rs:213–243。原 CLI 可以先因其他有效限制拒絕，不提前宣稱所有後續步驟已驗。原始 B 可獨立驗價，無須為了測價改真倉或鬆綁 R14。

| reserve 與用途 | 位置 | 原值 | exp | 更新 slot | 發布 Unix 秒 | 在 B 的秒齡 | floor(value × 2^60 / 10^exp) |
|---|---:|---:|---:|---:|---:|---:|---:|
| USDC spot | 13 | 99986626000000000 | 17 | 485943656 | 1798233372 | 53 | 1152767312884820856 |
| USDC TWAP | 456 | 99979454 | 8 | 485943626 | 1798233365 | 60 | 1152684625354510453 |
| cbBTC spot | 175 | 494400082756814850 | 13 | 485943826 | 1798233409 | 16 | 57000448728973663826665 |
| cbBTC TWAP | 462 | 4938910640000 | 8 | 485943825 | 1798233408 | 17 | 56941762861875655466182 |

USDC 的 spot/TWAP 最長 180/240 秒、300 bps、價格界限 [0.98,1.01]。cbBTC 為 120/120 秒、1000 bps、兩端界限停用。兩者 block_price_usage=0。按 B 的參數四筆通過價格檢查。這是獨立計算的預期值，新程式與真倉成功模擬仍待驗。

## 10. 四元、五層與唯一擁有者

沿用原縮寫。D=data/shared，A=components/task-contract，C=components/write-transaction，H=host/cli，Q、K、O、Sx、X、U 分別為 plugins/{rpc,klend,scope,solana-tx,tx-submit,terminal}，均位於 crates/。Sx 避免與掃描槽 S 混名。V=vendor/klend/programs/klend/src。

| 層 | 擁有的狀態及行為 | 禁止越界 |
|---|---|---|
| kernel/form | 重用 data!、machine!、validate_machine。 | 不加入任何 Scope 名稱、格式或價格政策。 |
| D 物件 | 不可變批次、角色需求、解碼輸入輸出、受檢十進位數、計劃用途上限與有型別的失敗。私有欄位，構造時核形狀、唯一性、範圍。 | 不解析 wire、不選來源、不取時間。沿用設定型別 Scope，新增型別使用 Oracle 或 ScopePrice 前綴。 |
| A、C 任務 | A 僅 TaskKind、TaskContract 的 Input/Output/KIND/AUTHORITY。C 的 PositionTask 唯一推進確認及執行權狀態，持有當次計劃用途，決定下一效果與唯一報告。 | A 不持演算法。C 不識插件實例、地址、解碼細節或 RPC。 |
| plugins 任務與私有操作 | Q 擁有 RPC 交換與單批回覆。K 擁有選倉、依賴、reserve 鏈形、索引角色、Clock 驗證、KLend 定點換算、價格時效、TWAP、全倉刷新和指令。O 僅擁有一輪 Scope 格式解碼狀態及其受檢價格事實。Sx 編譯，X 模擬，U 投影。 | O 不依賴 K、Q、C，不知道錢包、交易與 reserve 政策。K 不連 O 或 Q。任何插件不依賴 Host。 |
| H actor | 每命令唯一持有端點、transport、排程、當輪不可變批次和子任務回覆。以 descriptor 接線、記錄、傳值、釋放資源。 | 不從 bytes 推用途、不補價、不比較年齡、不判可簽、不另建快取或計劃。 |

O 新 crate 為 crates/plugins/scope，package kamino-agent-plugin-scope。內部只依 kernel、data。Host 依 A 及具體插件，在組裝點以型別對齊任務描述與實作。O 不需要執行時下載 scope-types 或引入 Anchor 依賴。新增 crate 納入現有依賴和公開面掃描，不能只把名稱放進豁免表。

### 10.1 共用任務契約

沿 A/src/contracts.rs:110–134、353–373 的型別宣告方式。下列任務均為 WriteAuthority::ReadOnly，不能推導出存 preview、簽名或送出權。名稱為草案，行為和資料歸屬固定。

| task-contract | 輸入 → 回覆 | 生產者 |
|---|---|---|
| ReadPositionSnapshotTask | PositionReadInput（已綁請求、callerFloor）→ PositionTaskResult<PositionSnapshot> | K 透過 H 注入的單端點來源完成探索。移除外部必須預知完整 AccountDemand 的矛盾。端點、時鐘、transport 透過既有執行上下文注入。 |
| ReadPositionBatchTask | PositionBatchInput（S 證據、探索最高槽、callerFloor、唯一有序需求）→ PositionTaskResult<ObservedBatch> | Q 僅作最終批次，H 在 K 的批次 port 上轉交。保留原掃描證據。 |
| DescribePositionOraclesTask | 已綁請求與 B 快照 → PositionTaskResult<OracleWork> | K 從 B 重建配置，回 NoExternalDecode 或 DecodeScopePrices(OracleDecodeInput)，不讓 H 預測來源。 |
| DecodeScopePricesTask | OracleDecodeInput → OracleDecodeAnswer | O 的單次 task machine。失敗用專有枚舉，不回 RPC 或交易結果。 |
| PositionPlannerTask | PositionPlanningInput（請求、同一快照、無外解或該輪 OracleDecodeAnswer）→ PositionTaskResult<PlannedPosition> | K 再核需求與事實的一致性。PlannedPosition 包含既有 PositionPlan 及用途上限。C 一次接收兩者。 |

讀取、列需求、解碼、規劃是同一個 C PlanPosition 要求內的有序子任務。H/src/host/position.rs:533–571 及 H/src/position_cli.rs:358 起的 KlendPlannerAdapter 負責順序和具體 port。K/src/lib.rs:149–193 與 collateral/snapshot.rs:1049–1058 的讀取終點拆開帳戶結構驗證和價格消費。不可在產生解碼需求之前再要求已有報價，亦不讓 O 反向回呼 K。K 的需求答案決定要不要呼叫 O，NoExternalDecode 也要在規劃時重驗。O 的完整答案原樣交 K 的規劃入口，先核失敗後才消費事實，失敗經 K 的型別映射回 C，不讓 H 解析其細因。任一失敗回原 C 的 read_failed 或 plan_failed，不走自製輸出。

## 11. Scope 解碼 task machine

### 11.1 私有格式與受檢物件

- OracleDecodeInput 限同輪、同網路、同 B。每個 feed 一個唯讀帳戶視圖，包含預期地址、實際地址、owner、executable、完整 bytes 和去重的非空索引集。以 B 的原帳戶物件生成，無從 CLI、歷史 preview 或 JSON 注入已驗事實的入口。K 私有維持 (reserve,spot 或 TWAP) → (feed,位置) 對照。O 不收 KLend 的 [u16;4]、映射政策、風險閾值或 Clock。
- 回覆 Decoded(OracleFacts) 或具型別的單一失敗。成功逐一返回 (feed,位置)、原始整數 value、十進位 exp、發布 Unix 秒、更新 slot、對應 B 與來源限制 SimulationOnly。不得返回浮點、KLend 風險旗標、執行許可或整張表。O 擁有十進位定點數的無損表示，K 擁有其到 KLend Fraction 的唯一換算。事實須帶回本輪請求的關聯，同一 B 仍核對實際輸入帳戶內容及索引集。可用不可變來源物件回連，無需新增持久化識別碼。拒絕反序列化為可信答案。
- 依 vendor/klend/programs/klend/Cargo.toml:39、vendor/klend/Cargo.lock:1403、2233–2235 選 scope-types 1.0.0，Kamino-Finance/scope 2fb674083e98ced60fc4df95814358926f28ea46。鎖定主網 owner HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ，executable=false，discriminator 598076dd0648b492，總長 8+32+512×56=28712。OraclePrices 的 oracle_mappings 位於 8..40，樣本為 4zh6bmb77qX2CL7t5AJYCqa6YqFafbz3QJNeFvZjLowg。當期 KLend 路徑無須另讀 mappings 或外部行情。
- 只讀所求位置 i，0≤i<512，受檢偏移 40+56×i。相對 0、8、16、24 各讀小端 u64 的 value、exp、last_updated_slot、unix_timestamp。尾端 +54 的 u16 在四個真實樣本均為 0，**不得要求它等於 i**。依 V/utils/prices/scope.rs 的陣列位置取價。保留欄不作版本或有效性的推測。value、發布時間須為正，exp 保留精確值，不截短為 u8。更新 slot 不可超過 B，不要求等於 B。K 另核 KLend 可表示範圍。

### 11.2 狀態、事件與答案全集

一次 run 消費一組需求。machine! 僅描述離散轉移。私有操作負責讀欄位、核數、取有序下一項和產生事件，不能跳過狀態直接封成功。外部只可呼叫 task，不能自行提交「已驗」事件。

| 開放狀態 | 允許事件 → 下一狀態或終態 |
|---|---|
| Accepted | RequestValid → CheckingFeed，RequestInvalid → InvalidRequest |
| CheckingFeed | HeaderValid → DecodingEntry，MissingBytes → Incomplete，IdentityMismatch → WrongFeed，UnsupportedLayout → UnsupportedFormat，MalformedHeader → InvalidData |
| DecodingEntry | MoreEntries → DecodingEntry，FeedFinished → CheckingFeed（仍有 feed），AllFinished → Sealing，BadIndex → InvalidRequest，EntryAbsent → MissingPrice，BadValue → InvalidData |
| Sealing | ExactCoverage → Decoded，CoverageMismatch → Incomplete |

Decoded、InvalidRequest、Incomplete、WrongFeed、UnsupportedFormat、MissingPrice、InvalidData 為互斥終態，均無後繼。成功只帶完整事實。失敗只帶固定原因、可取得的 feed 和位置，丟棄局部結果。輸入按唯一 feed、位置穩定排序，先驗身份和完整長度才讀值。每次讀成功恰消耗一個未處理項，剩餘項數嚴格遞減，最多每 feed 512 個，無輪詢、網路、時鐘、重試、持久化或共享可變狀態。資源上限由單批需求和帳戶大小共同限制。獨立測 machine! 所有合法邊、非法事件、終態封閉與真實回覆分類。

### 11.3 失敗翻譯

| 情況 | 對外行為 |
|---|---|
| RPC 429、逾時、暫時失敗 | Q 保留暫不可用原因，H 依同端點原有限退避。耗盡終止本次，v2 以讀取失敗並附固定細因呈現。 |
| 缺 Clock、null 必需帳戶、短回覆、批次錯序、O Incomplete | SnapshotIncomplete。區分未讀、證實不存在和可選缺席。依賴變化或觀測超界才觸發整輪重取。 |
| 非支援來源或鏈形、O UnsupportedFormat | UnsupportedConfiguration。無已知版本的格式不嘗試猜偏移。 |
| O WrongFeed、MissingPrice、InvalidData，或 K 價格過時、未來、零、溢位、超界、偏離 | PriceInvalid，保留固定可區分細因。明確錯 owner、地址或 discriminator 不降級用其他價格。 |
| O InvalidRequest | 若源自 reserve 配置越界，由 K 在派發前回 UnsupportedConfiguration。若受檢需求遭替換、重複或不可能事件，回 ContractViolation。 |
| 真倉 stale、Farm、無債、額度不足等 | 按第一個已證實原因保留原業務碼，不能為了驗價跳過既有拒絕。 |

H 只做型別轉交，固定原因映射集中在 K 的觀測邊界，C 決定報告狀態。失敗只阻止本次不可靠的操作，下一次有新資料可重新評估。不能生成永久交易封鎖。

## 12. 讀取、定價與操作不變量

1. **單端點與選倉。** Q 核 mainnet genesis，confirmed 完整 GPA 掃描 S，各頁保持同一上下文。依原 R1 選倉，保留真實頁數、成員、缺席。K 從選中 obligation 全部存借及目標探索需求，包括首借新資產、零倉存入。所有影響角色的探索回覆計入最高槽。保留必要 mints、token program、vaults、ATA、referrer、PDA、Clock、oracle 等，依操作區分必需及可選。見 K/src/collateral/snapshot.rs:1576–1719。
2. **能真正產生 B。** 現 K/src/rpc.rs:58–64 缺批次能力，snapshot.rs:1720–1805 逐筆讀回，H/src/host/rpc.rs:605–661 直接命中探索快取。四份 T28 都跨槽，這條路不能證明 B。抽用 Q/src/position_read.rs:637–742 的批次編解碼，接受既有 S 和完整 F，不額外掃描。F=max(callerFloor,S,探索最高槽)。每輪一次成功 getMultipleAccounts，confirmed、base64、minContextSlot=F，核 B≥F、長度、順序、null 位置、帳戶及回覆限制。需求超過單批容量明拒，不拆批。所有 lamports、owner、executable、bytes 只來自 B，移除 H/src/host/position_io.rs:65–135 的預讀時間與旁表回填。可執行旗標按角色驗證，Token program 可執行，feed 與 Clock 不可執行。不得把 21 個樣本地址當固定需求清單。
3. **覆核。** B 內重算整個需求與角色，配置或成員變動致依賴不符即丟整輪。chain.slot=B，evidence.min_context_slot=F。自動選倉或新建另作完整 T≥B 重掃，結果一致才保留 T，明選只核原倉。末次觀測距 S ≤32 slots。變更或超界同端點整輪最多再取一次，保留原選擇意圖，不擅自改倉或新建。不可拿兩輪相同地址混接。不要求 S=B，亦無跨槽原子全集保證，fork 一致性未證。
4. **鏈上時間。** K 核 SysvarC1ock11111111111111111111111111111111、owner Sysvar1111111111111111111111111111111111111、非可執行、長度、slot=B、有效 Unix 秒，再產生 ChainClock。不可用本機 observed_at、getBlockTime、更新 slot 差、reserve.market_price_sf 或 legacy_compat_snapshot 的補值代替。K/src/position.rs:103–160、247–253、394–452 的相容入口遇 Scope 或缺證不得進入受限能力。
5. **配置與價格。** K 在探索、B 及規劃共用同一私有配置判定。只接受 Scope-only 的兩條 [i,65535,65535,65535]，首位合法且在表內。全零、全 MAX、空洞、多段、混配與 Switchboard 拒絕。兩個 reserve 可共用一表，O 每個唯一索引讀一次，K 按各自角色取回並核完整覆蓋。V/state/token_info.rs:222–252、V/utils/prices/{scope,checks,utils}.rs、K/src/position_risk.rs:837–845、908–1134。用受檢寬整數，exp≤36，換算依 §9.1，縮放後非零。先拒未來時間，再分別核 0≤age≤各自上限。abs(spot−TWAP)×10000 < spot×bps，等於即拒。heuristic 啟用端含等號，block_price_usage 必須允許。禁止偽造 confidence 或以其他來源補價。
6. **每筆都必須可用。** 聚合旗標不代表尚未入倉的新增目標已經驗價。所有相關 reserve 必須各自取得當輪有效值和必要旗標。K/src/position_risk.rs:1288–1329 的同槽舊旗標不能補缺價，collateral/refresh.rs:373–402 的全倉檢查仍保留。四操作沿同一刷新結果算利息、收付與風險，尤其檢查 position.rs:1054–1158 既有和新建 deposit。保留 collateral/refresh.rs:35–62、193–265 的必要順序，每 reserve 一次 RefreshReserve，第六個 meta 是唯讀 feed，其他未用 oracle 按序用 KLend ID 佔位，再 RefreshObligation、唯一 V2 操作。不附加更新 Scope、額外 Clock meta、拆單或跳步。
7. **傳遞 T。** K/src/position_core.rs:409–455 已接受 selection_review_slot。H/src/host/position.rs:592–605、637–644、702–719 目前以 None 遺失 T。將真實 T 存於該輪受檢證據，blockhash 下限 max(F,B,T)，模擬請求和回覆共同核 max(F,B,T,blockhashContextSlot)，明選略去 T。收據、message、帳戶差異仍依 T24 驗證。

## 13. 只模擬的權限與輸出

K 從 B 完整角色集及 O 答案取最嚴格用途上限。任一 Scope 角色即 SimulationOnly，含非目標債務、首次借入及建倉。遺漏、重複、錯 B、異帳戶或上下限矛盾皆拒絕。只有完整證明不依賴 Scope 才可沿用原核准流程。用途為當輪事實，無法由 CLI、預覽、舊 digest 或預設值提升。

C/src/position_task.rs:730–763、963–1032、1097–1155、1462、1566 的 PositionTask 是唯一決策者。模擬及執行重規劃必經同一個受檢計劃入口。移除正式呼叫端能只遞交裸 PositionPlan 的旁路。舊測試或相容 API 不得把未知限制默認為可執行。

| 條件 | C 唯一容許的後續效果 |
|---|---|
| 預設或 --simulate-only，Scope 合法計劃 | 編譯、核費租、一次 simulateTransaction。成功從專用轉移直達 Simulated，保存收據，submitted=false，signature、digest、expiresAt 均 null。明示只模擬，無 StorePreview、無確認提示及到期警告，不借用 PreviewUnavailable。 |
| --execute 有原有效確認，重讀出 Scope | ExecutionDisabled，refused。不得發出重模擬、CheckSignerIdentity、ClaimPreview、簽送或查狀態。錯誤更早發生則保留該具名拒絕。 |
| 原預覽失效 | 無 mint/plan identity 早拒，有 identity 依原 needs_preview。禁止為補欄重規劃。 |
| 原核准非 Scope 案例 | D1 B 與 R11–R13 不變。只以離線替身覆驗 300 秒到期、重讀重模擬、授權、同 message 簽送、查狀態與重送上限。 |

R7–R10 成功需完整 v0 交易、正確全零簽名佔位、confirmed、sigVerify=false、replaceRecentBlockhash=false，網路費 ≤5000、租金 ≤10000000 lamports，協議費分列。實際 RPC 呼叫錯誤、逾時、err 非空或必要回覆缺失為 simulation_failed，禁止重試模擬。Scope 的 signer 接觸、真簽、送出及狀態查詢始終為零。

R15 沿用 tx-output/v2。已解析請求一律由 C 接受。讀取或規劃等模擬前失敗 refused，submitted=false，signature、digest、expiresAt=null，未知值逐欄唯一 missingReasons。保留原有 rejected、failed、unknown 及未知送達不可重簽規則。Terminal(PositionReport) → ProjectReport → WritingOutput → Reported，stdout 恰一份。只有投影或交付問題走 OutputFailed。文字與 JSON 一致，成功 0、業務失敗或未知 1、語法錯誤 2。D/src/position.rs:3928、3982–3995 已容許 simulated 無 digest/到期，核 schema、下一步和警告同步。無新增公開格式版本，不改 query 或 binding。

## 14. 可組合性與驗收證據

| 全局要求 | 局部保證及最小反例 | 驗收 |
|---|---|---|
| 真正同批 | Q 真批次，K 重建依賴，H 唯一傳值。探索與 B 同地址但不同 bytes、lamports 和年齡時，只能得 B 結果。 | T29、T30、T31、T33、T35 |
| 真實解碼可達 | O 核格式和數值，K 核角色和時效。尾端 index=0、兩倉共表、同 B 不同資料、錯交 spot/TWAP 各自可辨。 | T29、T32、T33 |
| 不會漏驗或重用舊價 | K 核所有依賴與新增目標，含僅非目標失效、全倉旗標仍滿、T>B。 | T33、T35、T36 |
| Scope 不可簽送 | O 只返限制，K 全倉收窄，C 支配每一個可達效果，H 只執行效果。以舊有效確認加非目標轉 Scope 驗反例。 | T30、T34–T37 |
| 完整報告不誤稱成功 | 每個子任務只有一份終態，C 收斂，H 一次交付。真實舊 CLI 早拒、真批價格、合法合成及新實機結果各自保存。 | T34–T38 |

原案採集證實單批及四個價格輸入可達，未證實新插件、全倉 CLI、主網成功或任何真送出。新舊測試須能獨立定位上述最小反例，不能以單次整體成功取代。主任完成 T38 時按 R1–R16 逐項寫明已證、未證及實機條件。

## 15. 修訂：明示 stale 刷新與 KLend V2 Farm 同步（R17–R19）

### 15.1 範圍與 stale 准入

僅限既有倉的 Scope 只模擬路徑（四操作：deposit/withdraw/repay/borrow）；非 Scope 與新倉不擴權。v1 主任補採顯示倉（stale=1）、USDC reserve 與 cbBTC reserve 亦明示 stale=1（USDC 同槽 price_status=0、cbBTC 跨槽 price_status=63），因此首版准許目標與非目標的單段 Scope reserve 明示 stale=1 與 obligation stale=1 一併在同一交易刷新；每個新准入 stale reserve 本身必須是已支援的單段 Scope（不能因另一 reserve 有 Scope 而放行 stale Pyth）。其餘 stale 組合（非此受限分支、非 Scope、新倉、legacy、缺完整 B）維持原拒絕；reserve 未在准入分支內仍回 ReserveStale。

准入必須同批（B）有完整角色、market/obligation/全部存借及目標 reserve、mints、vaults、ATA、referrer、Pyth/Scope 價、Clock、Farms program、所需 FarmState/UserState 與 executable 標記；同批有效 spot/TWAP、Clock（slot=B、有效 Unix 秒）。K 以明確新價逐個刷新 Reserve（禁止同槽無價回退、禁止用舊 reserve.market_price_sf／舊旗標補價）；每 reserve 核輸出價格 bits 及發布時間等於該輪事實、LastUpdate.slot=B、timestamp=Clock、stale=false、ALL_CHECKS、累積因子合法；零時間增量只跳過相應利息，不跳驗價。所有相關 reserve（目標＋非目標）逐一合格後才 RefreshObligation，Obligation 亦須在 B 清除 stale 且價格旗標完整；四操作消費同一份刷新後結果，K/position_repay.rs:632 的操作前風險改用刷新完成後、操作開始前的 health_after（非原緩存 health_before）。B 的舊彙總值刻意相反亦不得影響當輪決策。

### 15.2 Farm 角色、賬戶與 V2 同步

K 私有 (reserve, side collateral/debt) → FarmState/UserState 規則。V2 主操作側別：deposit、withdraw = Collateral(0)；repay、borrow = Debt(1)。僅該操作目標 reserve 的相應側配置參與同步；非目標 reserve 的其他側不在本次 CPI。目標配置非空時最終 meta 加 writable non-signer UserState、writable non-signer FarmState、readonly executable Farms program（deposit/withdraw 索引 14/15/16；repay/borrow 索引 9/10/12 或 12/13/14，按操作實際佔位表）。配置為空時保留兩 readonly KLend ID 佔位及 Farms program；借還末尾保留 deposit reserves。拒絕單邊填入、對調、額外戶、錯旗標、與敏感角色別名或未預期權限合併；不新增 V1 額外 Farm refresh、不拆單、不加額外 Clock meta、不自行建戶或領獎。

B 新增需求由 K 從 action＋完整倉＋目標配置派生：目標 USDC reserve collateral farm 為 JAvnB9AKtgPsTEoKmn24Bq64UMoYcrtWtq42HHBdsPkh；UserState PDA 為 Farms program `FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr` 下 [b"user", FarmState, obligation]，本例為 `4jbTo8HdSv6Wc2z6svcn7cj3eC2R8HA7uPoHQWaaXyEp`（bump 254，不能以 wallet 當 seed）；market authority PDA `9DrvZvyWh1HuAoZxvYWMvkf2XCzryCpGgHqrMjyDWpmo`（bump 248）。B 驗 FarmState/UserState 非 executable、owner=Farms、長度 8336/920、discriminator（FarmState c666d84a3f42a3be；UserState 48b155f94ca7ba7e）、Farm delegated、delegatee=obligation、owner=wallet、delegated、active u128 可表 u64；Farm 主/次 delegate 符合 market authority、總量欄一致、版本形狀等。FarmState/UserState 缺失、未讀、跨批不可推定 null；User 存在但未委派/錯 owner/錯 PDA 拒絕。主任補採已證 USDC UserState 存在、delegated、active stake=1,091,015,138、bump 254；首版不做 Init（缺戶一律拒絕，不自動建戶）。

K/collateral/snapshot.rs:1122 的 executable 允許集合原本只容 Token Program，T42 需按需求精確加入固定 Farms program（program executable true；FarmState/UserState/feed/Clock 等資料帳戶仍須 false）。保留原始 executable 證據，不能只用會丟欄位的 ChainAccount。B 以上原件保留，不以 T29 補新帳戶拼接。

### 15.3 指令、收據與不變量

刷新順序沿用 ComputeBudget、合資格 ATA 建立等前置 → 非目標 reserve 按 deposits 後 borrows 去重刷新、目標最後一次（本例 cbBTC、USDC）→ 一次 RefreshObligation（唯讀 market、可寫 obligation，再按原倉活動存款/借款順序帶可寫 reserve，本例 USDC、cbBTC；referrer 保留既有順序）→ 唯一 V2 主操作；每 reserve RefreshReserve 六 meta 維持（reserve、market、Pyth、Switchboard spot、Switchboard TWAP、Scope），中間未用 oracle 按 KLend ID 佔位、末格同一唯讀 Scope feed。Refreshed Reserve 每 reserve 恰一次、RefreshObligation 恰一次、唯一 V2 主操作。

收據（同一次 post 回讀）：FarmState/UserState 列 Existing 並核 owner、身分、authority、存活、非零 lamports、固定欄位、User 最終 stake 與實際 post obligation 相符及與報價交叉核；Farm 總量兩欄一致、按 B 舊 user 與 post user 有符號差額核總量增減；stake 不變允許 CPI 略過，不可要求 bytes 必相等；獎勵可合法更新，不整頁比相等；關倉先確認條件及關閉再驗 user 歸零；post 的更新槽依實際刷新角色核當次模擬槽，允許操作後 V2 再 mark_stale（不可要求最後 stale=0）；非目標僅刷新者應 fresh；保留 T24 全部收據、message、帳戶差額驗證。B 與執行銀行可能不同，B 加差額與 post 不符即使 err=null 亦拒絕，記收據不符。預設 K-only（B 驗 executable、post 以 owner/資料/lamports 核對）；若採更強 post executable 保證，T45 最小改 X/rpc.rs 與其測試，不可用 B 的 false 冒充 post。

刷新與 Farm 在任何受限分支只准 SimulationOnly：K 從當輪來源上限與擴充能力取最嚴格值；NoExternalDecode 仍可 ExecuteAllowed 但不可繞過擴充能力；舊裸 plan 入口丟用途者明確拒絕受限輸入；C 舊有效確認重規劃為受限計劃回 ExecutionDisabled，早於重模擬/CheckSignerIdentity/ClaimPreview/Sign/Submit/Status。成功 simulated、exit0、submitted=false、signature/confirmationDigest/expiresAt/nextAction=null、warnings 含 SimulationOnly、無 StorePreview/確認提示/到期提示/無 preview 落盤；signer 連線/真簽/send/status 為 0。錯誤沿用固定碼（UnsupportedConfiguration/SnapshotIncomplete/PriceInvalid/ContractViolation 等），失敗不換端點/目標/不重試模擬/不提升用途。

### 15.4 替代方案、限制與驗收

否決只移除 stale/Farm 拒絕（會把錯誤延遲至程式執行或破壞安全檢查）；否決只帶兩戶不核 post；否決為過關拆單（一次無簽 refresh 不會改變下一筆鏈上狀態）。不支援非目標 stale Pyth、新倉、獨立 Farm stake/unstake/claim、目標有配置 debt farm（原倉兩個 debt farm 空；如批准 debt farm 才另增借還兩側質押尾差切片）、Init（UserState 已存在；缺戶一律拒絕）。主網成功仍未證，必須由主任以公開端點無簽模擬、隔離空環境、無 signer/金鑰、小額（原提取 1000 collateral 或另存 100 liquidity）實測；實機 stale 三旗標按當輪 B 記錄，不要求重現 111。詳見 T40–T48 與 acceptance §9（T48 後）。
