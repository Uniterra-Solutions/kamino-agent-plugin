# Kamino Agent Plugin｜KLend 持倉管理需求（2026-12-25）

產品規劃司司長提案，主任彙總入計劃包。董事長原始要求：

> 讓 kamino agent plugin 新增支援對用戶抵押品的取出、存入；對債務的償還、額外借貸等基本的持倉管理操作。把任務拆小，逐步實作相關 CLI 工具之後，再由主任完成測試。要有 simulate-only 模式，並且交易預設帶 simulate，預設走公開 RPC。

## 1. 問題、目的與情境

持倉人查到某市場的 KLend obligation 後，需要能補抵押、取回可用資產、減少債務或追加借款，先知道錢包收付、債務、費用和清算風險如何變化。CLI 使用者及讀取 JSON 的工具應能以公開地址試算並取得鏈上程式模擬結果。只有授權持有人可透過獨立 signer 確認執行。模擬成功不保證日後成交。

## 2. 基線與範圍

基線 main `c9de91a`。`plans/20261217T1514Z-wallet-positions`、`plans/20261218T1359Z-live-rpc-portfolio` 為 approved；`plans/20261218T1825Z-withdraw-stake-transactions` 仍 draft 但已有實作。本次擴充其原先排除的借還範圍，保留已批准的唯讀查詢與綁定行為。

- **沿用** `deposit-collateral --liquidity-base-units N`：從本人 SPL underlying 存入抵押品；保留無持倉時原子建立 Vanilla obligation 及必要 UserMetadata。
- **沿用** `withdraw-collateral (--collateral-base-units N | --all)`：按 cToken 最小單位取回 underlying。`--all` 只限該 obligation 的該 reserve，不是最大安全可提量。
- **新增** `repay --liquidity-base-units N`：從本人同 mint 資金償還指定 reserve 現有債務。N 是本次最高扣款，按執行時債務與協議取整計算，預覽明列實扣與預估餘債。超過當下可償額拒絕，不自動改量。正好結清時顯示結果，不保證將來無利息尾差。
- **新增** `borrow --liquidity-base-units N`：在已有抵押的本人 obligation 借入指定資產，可首次借該 reserve 或追加既有借款。N 為錢包要收到的淨額，另列協議費與新增總債務，無法精確達到則拒絕。收款限本人相符 ATA，必要建戶須揭露租金。
- 四者均用 `kamino-agent`、`--market`、`--reserve`、選填 `--obligation`、`--wallet`、`--json`。單次一市場、一持倉、一目標 reserve、一項操作。
- **排除**：一般 reserve 存贖、按 underlying 指定提取、Vault/Earn、Multiply、Farms、流動性池、swap、批次、代還、任意收款、借款自動建倉、最大借款、repay `--all`、自動策略與新 Agent Skill。

## 3. 優先次序與分步交付

P0 依序交付可單獨驗收的 CLI 增量：

1. 封住未授權送出路徑，固定模式、RPC、輸出及測試替身。
2. 接通存入的無簽模擬並核對 RPC 封包。
3. 接通提取及 `--all` 回歸。
4. 實作定額還款與失敗案例。
5. 實作定額借款、費用及風險檢查。
6. 將四項接上共用確認、重模擬、簽名、提交與結果追蹤，在隔離環境驗證。
7. 主任獨立重跑 R1–R16，逐條記錄版本、輸入、預期、實際與通過／失敗。

各步先交付對應測試。P1 候選：有扣款上限的全額還款，另案決定。

## 4. 模式與 RPC 契約

現況：README、CLI main、host/write 與 docs/signing 對 P0 主網可寫入與否說法不一致，不能假定目前程式已封鎖主網。

- 無模式旗標與 `--simulate-only` 完全等效。明確實行四項命令會連 RPC 讀取、建交易、模擬、輸出預覽與結果後退出。TTY 不詢問簽名，無 signer 也可用。只模擬仍會向 RPC 提交公開地址與交易意圖，help 須說明。
- 唯一送出語法：保留原參數重跑並同時給 `--execute --confirm-digest <64 hex>`。單給其中之一、與 `--simulate-only` 混用、舊式 TTY 確認或 `--yes` 均不得送出。不接受環境變數或 stdin 隱式授權。不得提供跳過模擬開關。
- RPC 優先序：`--rpc-url` > `KAMINO_RPC_URL` > `https://api.mainnet-beta.solana.com`。逐層 trim，空白跳過，首個非空但無效即報錯。預設 `mainnet-beta`，其他網路拒絕。帳戶、報價所需鏈上讀取、模擬、費用、提交、查狀態共用同一選定 RPC，不靜默切換。Portfolio／Metrics URL 只供查詢。測試預設環境維持離線。
- 主網寫入門檻見 D1。

## 5. 限制與非功能要求

- CLI 僅讀 `--wallet` 或本機唯讀 binding。執行時只透過 `--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET` 的 Unix sign socket 取公開身分及簽精確 message。本機驗簽，不讀私鑰、密語、keychain 或 control socket。輸出與日誌不得洩漏密鑰、RPC 憑證、完整簽名交易。
- 明示 N 限十進位整數 1 至 18446744073709551614。按 mint decimals 與協議定點規則運算，禁止浮點、截斷輸入或溢位。JSON 金額與比率以精確字串表示。風險依完整持倉、有效價格、利息、reserve 限制及協議規則判定。資料不足、需要未支援指令、超限或無法驗證時停止，附可操作原因。
- 新版 digest 綁操作、網路、錢包及預期 signer、market、obligation／建立計劃、reserve、mint、單位及數量、收付帳戶、報價與風險界限、費用上限、建戶與租金、政策版本及原始到期時間。執行須能取回原預覽並重算核對，僅憑任意輸入 digest 不放行。沿用網路費上限 5,000、租金上限 10,000,000 lamports，協議借款費另列。blockhash 可更新，但新 message 必須重新模擬。

## 6. 驗收條件

以下每條依序列出前提與輸入、動作、預期和檢查方法；任一預期不符即失敗。執行成功案例均使用隔離測試授權、假 RPC 及測試 signer。拒絕發生於簽名前時，均須驗證零簽名、零提交。

- **R1**｜提供相異的 `--wallet` 與 binding，或只給 binding，對四指令選倉。應依顯式地址優先且不改 binding。完整掃描一筆沿用，多筆須明示，缺地址、資料不完整、錯 owner／market／reserve 拒絕。以 fixture 比對目標與 store 前後內容。
- **R2**｜用有倉及零倉樣本存入 N，核對來源餘額足夠、cToken 向下取整、反算實扣向上取整且不超 N，只有零倉未指定目標可建 Vanilla。用 rounding、PDA 向量及解碼指令驗證建戶、租金、入帳量。零產出或餘額不足即拒絕。
- **R3**｜對有存量樣本分別提取部分與 `--all`，核對 cToken 減量、向下取整的 underlying 到帳及最後無債全取的關倉警告。無倉、超額、流動性不足或提後不健康須拒絕。比對 quote、指令與錯誤碼。
- **R4**｜對無利息整數樣本欠 100、還 40 或 100，應分別實扣 40／100、餘債 60／0。另測利息尾差、無債、錯 mint、還 101 和餘額不足。以獨立向量驗證尾差及拒絕原因，確認無額外借款或建倉指令。
- **R5**｜用足額抵押且目標債務為零／非零的樣本借 N，核對本人 ATA 淨增 N，總債增加 N 加協議費，預覽列前後債務及 LTV。用含非零費率向量比對指令和報價。無倉、無抵押、超額度、流動性不足或違反風險上限均拒絕。
- **R6**｜輸入 1、超過 2^53 的合法數及允許上界，核對解析與 JSON 無精度損失，另測缺量、0、負數、小數、指數、u64::MAX、溢位、錯單位或互斥旗標，均應拒絕。用解析測試將數值合法性與資金是否足夠分開判定。
- **R7**｜四項有效案例各跑預設與 `--simulate-only`，涵蓋 TTY、管線、JSON 及不存在的 signer socket。應回報 simulated、送出為否、無交易簽章，退出 0。以呼叫紀錄驗證有 simulateTransaction，無 signer 連線、確認提示、提交或查交易狀態。
- **R8**｜明示確認參數不齊、混用模式、傳 `--yes` 或跳過模擬旗標，應在解析時退出 2。主網未授權版即使參數完整、換 RPC 或配置 signer 仍拒絕執行並退出 1。以 CLI 矩陣與替身計數驗證。
- **R9**｜組合旗標、環境、空白、缺省、無效 URL、429、逾時及非支援網路，執行四項。以攔截 transport 驗證第 4 節優先序、全程單一端點、錯誤不降級，不實際連網。另驗證 query 與本機 binding 原行為。
- **R10**｜擷取模擬請求，獨立解碼 base64 為含正確簽名占位的完整 Solana 交易，核對 v0 message、blockhash、confirmed、sigVerify=false、replaceRecentBlockhash=false。僅含 message 判失敗。注入程式錯誤、回應缺欄或逾時須非零退出，不產生可執行確認。以封包解碼及 spy 驗證。
- **R11**｜模擬成功後跨程序重跑，逐項改動綁定欄位、換 digest 或以假時鐘推進至原預覽滿 300 秒，均須拒絕並要求重做預覽。未過期且一致的對照組可繼續。以固定時鐘、報價和 digest 向量檢查。
- **R12**｜給有效確認，重讀狀態並重新模擬。以呼叫序列驗證 signer 身分相符、當次模擬成功且費用合限後才簽名一次，簽名 message 與模擬逐 byte 相同，本機驗簽通過才提交。注入錯公鑰、鎖定、費用未知／超限、模擬失敗或錯簽，均不得提交。
- **R13**｜分別注入簽前與簽後 blockhash 過期、提交逾時、重送及確認回應。簽前更新必重模擬，簽後不得重簽或換交易，最多重送相同 bytes 兩次。只有 confirmed／finalized 且無鏈上錯誤才算成交，未知須保留可查簽章並提示先查狀態。以 RPC 軌跡、簽名次數和退出碼判定。
- **R14**｜注入 stale、緊急停用、缺價格、未支援 farm、超出交易大小或無法安全計算的案例。檢查各項操作按適用限制明確拒絕，不能跳過必要 refresh、靜默拆單或改用其他持倉。以負面 fixture 比對錯誤碼與指令。
- **R15**｜同一成功、拒絕、模擬失敗、已確認、結果未知案例各輸出文字與 JSON。比對版本、模式、狀態、目標、單位、收付與費用、風險、警告、可用時的 digest／到期時間、錯誤及下一步。模擬成功或已確認退出 0，業務失敗或未知 1，語法錯誤 stderr 與 2。用快照及敏感字串掃描驗證。現有 `tx-preview/v1` 無 status，新語意需明確版本化並提供遷移範例。
- **R16**｜主任在禁止外網、無真金鑰及 keychain 的環境重跑預設測試與四指令整合矩陣，核對全部通過且外連及真簽送皆為零。沿用 `fixtures/klend/collateral`、`fixtures/rpc`、`fixtures/transactions`、`crates/host/cli/tests/write_acceptance.rs` 與 `write_wiring.rs`，補借還向量。主網 smoke 只限手動 `KAMINO_RUN_MAINNET_SMOKE=1` 配合明選 ignored 測試，僅無簽模擬。提前拒絕要記為未完成模擬，主網觀察不阻擋發布。

## 7. 待決事項（D1–D4，擁有者：董事長）

- **D1｜主網真寫入**：A) 先封鎖並離線驗收完整流程，獲准後才開放（產品司建議）；B) 開放四項明示 `--execute` 真主網寫入，但只在 `--execute --confirm-digest` 有效時。主任按董事長「交易預設帶 simulate」原話建議 **B**（預設模擬，明示才真送）。若選 A，交付標示「主網僅模擬」，不可宣稱已能實際調倉。
- **D2｜送出語法**：改用明示 `--execute --confirm-digest`（主任／產品司建議），或保留舊 TTY／單 digest 送出。代價：舊腳本須遷移，舊 digest 不再有效。建議 **A**。
- **D3｜首次借新 reserve**：允許有抵押的既有 obligation 首次借指定 reserve，或限定已有同 reserve 債務。建議 **A**（首借與追加同一風險檢查）。
- **D4｜還款範圍**：本期定額還款（建議），或同時支援 `--all` 加最大扣款上限。若必須一次清償，需增列利息變動、扣款上限與清償結果驗收。建議 **A**。

**2026-12-25 董事長批准**：全部按建議定案——D1 B（主網可明示 `--execute --confirm-digest` 真送出，預設只模擬）、D2 A（取消舊 TTY／單 digest 送出路徑，舊 digest 失效）、D3 A（允許在已有抵押的 obligation 首次借新 reserve）、D4 A（本期定額還款，不支援 repay `--all`）。

## 8. 修訂：明示 stale 刷新與 KLend V2 Farm 同步（R17–R19，2026-12-26）

董事長於 item 329 批准擴充 stale／Farm 範圍，令原錢包在主網無簽模擬成功後才建立知識庫；採建議方案：原提取 1000 首選、另准原目標存入 100、首版只支援既有倉 Scope 只模擬路徑、准許刷新明示 stale 的 obligation 及單段 Scope reserve、支援既有合法 delegated 抵押 Farm UserState 及 V2 自動同步、目標 debt farm 有配置先拒絕、首版不做 Init。原有 R1–R16 不變；R14 細化為「僅已證可刷新且必要 Farm 證據完整可模擬，其餘拒絕」。

- **R17｜全倉刷新。** 對固定兩 reserve 倉窮舉 obligation、目標、非目標三個 stale 位元的 8 種組合。其餘有效且只有旗標不同時，刷新結果應相同。以主任補採（三個 stale 位元 111，USDC 同槽 price_status=0、cbBTC 跨槽 price_status=63）同時改用當輪新價，對照 T29 的 100。改舊價為其他非零值或舊旗標為空不應改結果。刪除任一新價、同槽 None 配舊滿旗標、篡改非目標 TWAP、未來 Clock 關係、非布林 stale、跳過任一刷新或漏出未刷新風險值必被檢出。新倉、非 Scope 與 legacy 對本次擴充輸入維持原拒絕。
- **R18｜Farm 配對及回讀。** 以主任補採 24 筆核對，相應投影驗 USDC UserState 已存在及已質押，存提既無 Init 亦無 Farm 租金。核原提取 1000 與另存 100 的 stake、總量與 ATA 差額，拒絕錯誤側別、錯 PDA、程式標記互換、缺 User、錯差額及僅 err=null 的假成功。借還目標無 debt farm 的合法配置維持兩佔位。
- **R19｜真主網里程碑。** 保留原四案；首選原 `withdraw-collateral --collateral-base-units 1000`，另准同一錢包／市場／倉／USDC 目標的 `deposit-collateral --liquidity-base-units 100` 作替代（兩者皆屬極小額；主任主網觀察先用小額）。最少一筆原倉存提實際讀取並回驗這對已配置 Farm 帳戶，經正式路徑無簽模擬成功（exit 0 simulated、submitted=false、零簽送、無 preview、無確認憑證），確認提存差額，才解鎖 item 310 知識庫。實機三個 stale 旗標按當時 B 如實記錄，不求市場重現 111；若實機自然已 fresh，記錄該事實，歷史 stale 路徑以離線證明。不得以借款、單純刷新、早拒、離線成功或唯讀採集替代；其餘原案按實機條件逐項判定，限流等不足以證明業務拒絕。
