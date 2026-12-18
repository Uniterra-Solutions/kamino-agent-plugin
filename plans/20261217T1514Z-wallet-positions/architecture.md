# Kamino Agent Plugin｜CLI 錢包綁定與前端持倉核對

**架構設計司提案 · 2026-12-17 · 20261217T1514Z-wallet-positions**

查 A 時，就算途中改綁 B，報告也要寫明查的是 A。若某一筆存款在提款佇列中，金庫持有份額可能已是零。此時應顯示待提款單。若提款佇列停止同步，即使其餘資料全數成功，也不能向使用者說「沒有持倉」。這是本設計的核心驗收案例。

## 1　需求依據與裁決

董事長原文

> kamino agent plugin裡面有新的需求。你按照 $engineering-judgement-toolkit:architecture-design-methodology ，對本次需求進行架構設計。

董事長就同一份本機設定和網路的地址數量，以及首版「所有持倉」範圍的答覆（e720）

> 一個預設地址，換綁前確認

> 只要是kamino前端上有的，都要顯示出來。我不太清楚這個scope到底有多大

董事長對顯示範圍的裁決（e732）

> 持倉頁全部欄位

本案以 Portfolio → Positions 的唯讀內容為對照，含該頁適用的美元欄位、收益、損益、借款比例及年化收益。原草案暫緩美元估值的條款在這些欄位上已被後續裁決取代。仍保留 R4、R5 所需的逐帳戶存借明細。Rewards、Activity、兌換歷史、整體投資組合走勢、點進個別產品的管理頁與交易動作不在本次頁籤範圍。畫面上的收益率若包含激勵，仍要按相同口徑顯示。

原計畫的目的原文

> 同一錢包可在多個 Kamino 借貸市場有部位，同一市場也可有多個獨立借貸帳戶（Obligation）。使用者若只查到其中一個帳戶，可能漏看負債。第一版要讓使用者能核對查的是哪個錢包、每筆存借屬於哪個帳戶，以及這次查詢是否完整。

附錄逐字收錄產品草案，包括優先順序、R1–R8、成本與限制。董事長後續答覆優先。原文中「建議」與直接持倉限制不能蓋過後續答覆。下文的資料分組、型別、狀態、判定表和測試均為鯨魚娘的設計提案，未代改產品條款。

## 2　「前端上有的」要查多大範圍

[官方 Portfolio 使用指南](https://docs.kamino.com/learn/portfolio/how-to-view-your-portfolio)把 Positions 分成 Earn、Multiply、Borrowing、Liquidity。畫面會按資產分組，底下可能有多個帳戶。[Portfolio API](https://docs.kamino.com/build/developers/portfolio) 的七個產品區段加上提款單則是資料來源的分類。兩者不能直接畫等號。下表提出以錢包可見的經濟權益為單位，畫面分組只是同一明細的檢視方式。

| 來源區段 | 建議顯示及識別方式 | 忽略或重算的風險 |
|---|---|---|
| lending | Borrowing，按 obligation 地址保留市場、存借兩側及每筆 reserve 和 mint | 不能只看有負債的帳戶，純存款也要留 |
| multiply | Multiply，按 obligation 展示槓桿、抵押品與債務 | 和鏈上掃描命中同一帳戶，只列一次 |
| leverage | 顯示原分類，保留 obligation 及兩側資產 | 未核對畫面分組前，不硬併進 Multiply |
| earn | Earn，按 vault 列份額、標的 mint 與數量 | 同名不同金庫分列，已質押與未質押的份額拆解不能再加回總份額 |
| privateCredit | 按 vault 保留產品標籤及份額 | 同一金庫跨標籤出現時核對身分，底層貸款不當作使用者直接負債 |
| liquidity | Liquidity，按 strategy、shareMint 列份額及 token A、B 明細 | 兩個標的是組成資訊，不重複列成三份本金 |
| staking | 依來源粒度列 farm、mint、質押數量及可取得的子帳戶識別 | 同一份額若已列在金庫，保留關聯，沒有證據則不合計 |
| withdrawTickets | 按 ticket 單列剩餘憑證、標的數量、reserve、vault 或未關聯、失效標示 | 即使份額為零也要列。未關聯或失效不等於不存在，不把憑證當標的 |

識別鍵均以網路、查詢地址及權益種類為前綴。重複來源相同內容只留一筆並記錄出處。相同鍵內容衝突時保留兩份觀察和時點，標記待核對，禁止最後一筆覆蓋。缺唯一鍵的觀察以來源及原始列位置保存並報缺口，不能靠名稱或金額猜配對。借貸同帳戶多項資產按方向、reserve、mint 保留來源明細，存借不抵銷。

**對齊的限制。** [官方產品目錄](https://docs.kamino.com/products)另有 [Omni](https://docs.kamino.com/products/omni) 等產品。公開 Portfolio 契約沒有獨立 Omni 欄位。若前端顯示此權益，需用帶持倉的核對樣本確認其來源或增補讀取途徑。未有證據前列為待核範圍，禁止以七個陣列都有值作為前端全覆蓋的證明。借款掛單與兌換限價單也要區分未成交意向和既有持倉，不得將意向當成當前負債。若出現未識別產品，保留可安全呈現的名稱、識別碼和缺口，避免靜默漏列。

**核對方法。** 固定一份有日期、網路、頁籤與欄位版本的對照表。逐個畫面樣本記錄展開後的資產、帳戶、單位、欄位適用性、原始時點及預期來源。比較「畫面有、CLI 無」「CLI 有、畫面無」「同筆欄位不同」三組差異。前兩者須解釋分組、版本或資料範圍，第三組先分開顯示精度、計價方式和時點。不可為追求畫面一致丟棄已核實的鏈上借款。這次查閱公開指南、官方截圖及 OpenAPI，未連接實際錢包，未驗證登入後逐筆一致。

## 3　現有程式與測試基線

本機 TszKins-Mac-mini.local，專案 kamino-agent-plugin，main ＠ 0776cb6737aab43230397195c4c85c59faf21eca。初查工作樹乾淨，計畫封面為 draft，沒有修訂檔。原始需求位於 plans/20261217T1514Z-wallet-positions/requirements.md。

| 證據 | 設計影響 |
|---|---|
| crates/cli/src/main.rs → crates/core/src/lib.rs 的 VERSION | 入口只印版本。無設定、RPC、持倉模型、業務狀態機或既有狀態要遷移 |
| Cargo.toml、Cargo.lock、vendor/README.md | 只有兩個工作區套件。KLend v1.28.1 為排除在編譯外的參考快照。合約與 klend-interface 各有 BUSL 授權條款，不把合約源碼搬入產品，採用未修改介面前另核授權與鎖定版本 |
| vendor/klend/libs/klend-interface/examples/user_position.rs | 固定市場、tag=0、id=0 推一個地址，且用憑證及浮點示範，無法驗 R4、R5 |
| 該介面的 src/state/mod.rs、obligation.rs、reserve.rs、common.rs、src/fraction.rs | 解碼器檢查最短長度、識別碼與對齊，還須核對程式擁有者、支援的布局、錢包 owner、關聯市場與資料時點。pending_owner 不代表現任 owner |
| 該介面的 src/state/mod.rs 測試及 tests/integration/test_from_account_data.rs、test_ctoken_exchange_rate.rs | 前者按固定大小與獨立雜湊判定，後者對測試環境帳戶及往返結果。都未驗證本 CLI 的覆蓋、精度或輸出 |
| 本次執行 cargo test --workspace --locked --offline，建置目錄另置 | CLI、core、文件測試均為 0 項，只有編譯基線，R1–R8 和前端對照尚未實作或通過 |

## 4　持倉頁欄位如何對照

| 畫面證據 | 候選資料與判定 | 驗收缺口 |
|---|---|---|
| 官方截圖 Earn 的 Asset、持倉筆數、Balance、Total Earned、APY | 用 mint 分組並保留 vault 明細。餘額分別列標的及美元，另查金庫損益與收益率。只有完整組別才報總筆數 | 累積收益和含幣價變動的美元損益須按前端口徑區分。需驗多金庫權重、期間、費用及質押份額 |
| 官方截圖 Multiply 的 Position、Net value、P&L、LTV、Net APY | obligation 及資產對，參照 netValue、ltv、netApy，逐帳戶補查 P&L，保留負收益和零 | P&L 的計價幣、質押匯率選項及歷史截斷須核對。缺資料不能把未實現損益當零 |
| 指南確認 Borrowing 有持倉列 | 逐帳戶及資產保留市場、存借數量與美元值、淨值、LTV、適用收益與淨年化率 | 公開 Positions 截圖沒有此段完整表頭，列名、分組、額外欄及排序須逐項核實 |
| 指南確認 Liquidity 有持倉列 | 以策略、份額、雙資產、淨值、策略損益和收益率組裝 | 同樣缺全表頭。須核對獎勵計入方式、費用與觀察期間 |
| 額外來源區段及提款單 | 身分、歸組、單位和適用欄位由畫面對照表決定，無法歸組時明列補充資料及原因 | 保留可核實事實，不擅稱前端另有固定分組。新增產品或適用欄位未映射會使對齊未證 |

每一欄指定「頁面版本、分組、顯示名稱、適用條件、數據定義、單位、來源、來源時點、顯示精度、缺值語義、固定樣本」。畫面列按其分組顯示，提供完整的底層帳戶明細。文字可分行，JSON 保留結構及精確值。以相同資料驗證兩種投影，不比較畫面顏色或逐字排版。

**欄位有三種回答。** 已知值附單位及來源，確定不適用附規則，未知附原因和影響範圍。只有證實前端在該情況本來就不定義該值，才可判不適用。負數、數值零、來源 null、欄位缺失不可混用。百分率保留原始十進位比例，顯示時只乘一次 100。以 -0.0446 顯示 -4.46% 為例。不可把年化率倒推成已賺金額。

**資料代價。** [Portfolio 原始契約](https://docs.kamino.com/build/api-reference/portfolio/portfolio-source-data) 提供持倉及多項估值，歷史損益和部分彙總須補查。若需補查的獨立借貸帳戶、金庫、流動性策略分別為 O、V、L，按每個借貸帳戶一次損益、每個金庫與策略各一次損益和一次指標計，這條參考路徑需 1 + O + 2V + 2L 次 HTTP 讀取，另計 RPC、重試及特殊產品。這是計畫估算，沒有宣稱延遲上限。相同鍵與時點的請求只做一次，併發與等待上限由外部讀取任務管理。第三方可知該公開地址被查詢，應在唯讀用途說明中揭示。禁止送出本機設定內容、密鑰或代表使用者執行任何交易。

來源核對
- [逐帳戶損益](https://docs.kamino.com/build/api-reference/borrow/user-and-loans-data/obligation-pnl) 會回報 status、reasons、accountingVersion 及可能的 truncatedHistory。部分或截斷時，不能將損益宣稱為全期。
- [金庫損益](https://docs.kamino.com/build/api-reference/earn/user-data/user-vault-pnl)、[金庫指標](https://docs.kamino.com/build/api-reference/earn/vault-data/vault-metrics) 和 [收益說明](https://docs.kamino.com/learn/lend/earning-yield) 有多種期間與理論值，不能任選一欄作為前端 APY。
- [流動性損益](https://docs.kamino.com/build/api-reference/liquidity/user-data/user-pnl)、[策略指標](https://docs.kamino.com/build/api-reference/liquidity/strategy-data/strategy-metrics) 區分資產和收益來源。APR、APY、獎勵 APY 不可互換。

## 5　四元與五層的責任

| 四元 | 本案內容 | 狀態如何推進 |
|---|---|---|
| 物件 | 設定範圍、已驗地址、綁定修訂、查詢身分、權益鍵、資產、觀察值、缺口、報告 | 不自行改變，只有帶型別的資料 |
| 操作 | 驗證地址、比較新舊目標、歸屬核對、定點換算、欄位對照、去重、完整性歸約 | 私有純函數，只依輸入產生答案，沒有 I/O 或隱藏時鐘 |
| 任務 | 處理綁定、建立查詢目標、蒐集權益、補欄、核對、輸出。外部任務各自處理讀寫 | 每一任務只持本次進度，消費操作答案及注入機器的公開結果，交回較粗的結果 |
| 行動者 | 每次 CLI 啟動的一個 Host | 持本次執行身分、設定修訂及不可變目標，按任務結果查表啟動下一任務。跨進程持久狀態只有本機綁定 |

先保留現有兩個 Rust 套件。建議 core 放 kernel、data、components，cli 放 plugins 和 host，依賴維持 cli → core。五層各有一項可查證責任，不要求拆五個套件。

| 位置 | 持有及讀取的宣告 | 不應出現 |
|---|---|---|
| kernel | machine! 與 data! 兩種形式，從同一宣告列舉狀態、事件、缺格、重複目標及不可達狀態，檢查欄位型別和可見性 | 任何具體產品、狀態集、金額規則或網路 |
| data | 只放跨邊界的資料形狀及公開結果型別。識別碼、slot、時間、方向、份額與標的分型 | 行為、全域單例、外部 SDK 型別、私有中間欄位 |
| components | 綁定、持倉、欄位核對任務。讀取共用宣告及 Host 傳入的抽象任務機器。持本次候選、待補資料集合與證據 | 提供商、網址、檔案路徑、具體插件型別、重試與計時 |
| plugins | CLI 輸入與輸出、本機條件寫入、Portfolio 資料、KLend 鏈上資料、指標等任務。讀取共用資料及自身規格 | Host 或其他插件的實作、產品範圍決策、整體完整性判定 |
| host | 按值注入各任務宣告，表驅動啟停、傳遞不透明結果、授權共享寫入，統一提供外部輸入與時鐘讀值 | 具體帳戶、利率、產品分支、直接呼叫純操作、等待或重試狀態 |

判斷依據是更換資料供應方式後，地址確認、不能漏負債、精確數量和前端欄位的含義仍要成立。故建議這些規則留在組件。RPC 位移、外部錯誤碼、解碼、檔案系統和版面格式隨實作變動，留在插件。KLend 特定的位元運算和協議捨入由讀取插件內的私有純操作負責，產出具來源的標的數量與利息基準。組件判斷能否採用及對應哪個欄位。換一個提供已換算值的來源，必須通過同一組獨立數值測試。

## 6　邊界與狀態表

### 6.1　資料和寫入權

- Scope 由本機設定檔身分及網路決定。Binding 是未綁或單一已驗公鑰，附修訂代號。檔案以版本識別，未知版本、毀損或讀取失敗不可當作未綁而覆寫。設定位置在版本庫外，預設只供該使用者讀寫，無既有設定需遷移。
- 所有外部輸入都走唯一建構入口。地址須 Base58 解碼恰為 32 bytes，不要求曲線或所有權證明。先驗證再顯示。建議透過不回顯的互動輸入或標準輸入接收，避開命令歷史、程序參數和解析器原文錯誤。模擬私鑰陣列、長密鑰、無效字元一律回固定原因。僅憑 32 bytes 無法區分同格式私密種子與公鑰，必須明示只提供公開地址。
- Host 獨佔共用設定寫入授權。綁定任務只交回以舊修訂為條件的提案。儲存插件在同一把跨進程鎖內重讀版本、同目錄寫暫存檔、同步並原子替換。刪除亦以修訂保護，保留不含地址的修訂標記防止先刪後綁衝突。提交前失敗舊值不動。已替換但確認不明時重讀核對，無法核實就報未確定，禁止假稱仍為舊值或自動重寫。
- QueryTarget 固定 request、scope、wallet、revision、讀取起點及頁面版本。每個回覆都綁回這次請求。來源未回送錢包時由請求上下文配對，不能把該結果說成已由鏈上驗主。設定改動不影響進行中的查詢，輸出不再讀取目前綁定。
- Observation 具有權益鍵、欄位、值與單位、來源、讀取時間、資料時間及可用 slot。缺口具有影響範圍、原因與下一步。報告只在封存時由證據產生一次，文字和 JSON 共用，不另存快取或第二份完整性旗標。

### 6.2　組件與行動者

下表中箭頭右側若為結果即終止。每列只接受該次已派發任務的結果。型別外事件、過期回覆和重複終結不推進，不寫設定，留下不含原始輸入的契約錯誤。終態沒有後續操作。

| 綁定任務階段 | 允許答案 → 去向 |
|---|---|
| 核對輸入 | 拒絕 → 安全錯誤。合法 → 讀取綁定 |
| 讀取綁定 | 無法判定 → 設定錯誤。查看、同址或已解除 → 現況。初綁或解除已綁 → 提交提案。不同地址 → 等確認 |
| 等確認 | 顯示已驗的新舊完整地址與網路，明確同意 → 提交提案。取消、無回應或非互動未確認 → 原值 |
| 提交提案 | 回交 Host，任務結束。Host 只在取得提案後啟動儲存任務，結果為已套用、衝突、未提交或未確定 |

| 查詢任務階段 | 允許答案 → 去向 |
|---|---|
| 取目標 | 未綁 → 提示先綁。讀失敗 → 設定錯誤。有目標 → 凍結目標並開始蒐集 |
| 蒐集 | 收齊預定來源的終結結果，含失敗與未知 → 對應權益。無可用事實 → error |
| 對應權益 | 有需補讀的鍵 → 補欄。無需補讀 → 封存 |
| 補欄 | 每一鍵收到已知、部分、不可得或無法判定的終結回答，全部結束 → 封存。局部失敗保留已知值 |
| 封存 | 完整性歸約 → complete、partial 或 error。沒有持倉只是 complete 且零筆的顯示結果 |

Host 的表只需「輸入 → 綁定任務、查詢任務或輸入錯誤報告」「變更提案 → 條件儲存任務」「最終報告 → 輸出任務」「輸出成功或失敗 → 結束」。啟動失敗、取消或輸出失敗時逆序釋放已取得的資源，不重做已提交寫入。綁定和查詢是互斥命令。若把前表四個階段和後表五個階段當作同時活躍，會得到 20 個全部不成立的雙活躍組合。分開只需 9 個局部階段，無跨命令跳轉。這是控制階段數，並非資料值或全圖已驗證的路徑數。

### 6.3　插件交回何種答案

外部讀取任務從已受理到讀取中，得到續頁時在內部續讀，完整終止時交回範圍證據，遇中斷則帶回已讀結果和未查明範圍。無法繼續、拒絕、逾時、重複游標及額度用盡均須終結。分頁只適用於確有此機制的來源。重試、游標、連線和等待不出插件。組件僅讀取終結分類與資料，插件互不呼叫。解析、確認、儲存及輸出亦各以任務宣告受理、終結及失敗，沒有旁路。

- Portfolio 讀取交回產品紀錄與各區段同步證據。官方來源的 HTTP 欄位及錯誤碼在邊界翻譯。目標網路若沒有可信對應，回報不支援，不能默換主網。
- KLend 讀取交回帳戶事實、儲備換算與未解項目。候選做法是以指定網路、程式、Obligation 識別碼及 owner 做全域帳戶查詢，獨立於市場清單。原生 getProgramAccounts 不假設有分頁。確認供應商對截斷和布局的保證，另支援有游標的等價來源。結果逐筆核對實際 program owner、錢包 owner、market 和 reserve，停收新款的市場照查。壞資料不能當作空帳戶。鏈上額外發現的帳戶必須保留並標示來源差異。
- 指標讀取接收已去重的權益鍵及計價口徑，交回欄位事實和品質。若鏈上與前端數字的口徑或時點不同，分列觀察及差異，不能互相覆寫。
- 輸出只讀一份 Report。建議欄位為 schemaVersion、command、binding、target、observedAt、slotRange、scopeVersion、coverage、status、groups、positions、issues。欄位依命令分型，未綁不得混入舊結果。JSON 的 stdout 僅有一份文件，互動提示隔離，文字與 JSON 共用原因和重試提示。格式破壞性變更升主版本。

## 7　何時能說查齊

**先證明範圍，再檢查每筆資料。** 依 [區段狀態說明](https://docs.kamino.com/build/developers/portfolio/response) 與 [OpenAPI](https://docs.kamino.com/build/api-reference/portfolio/portfolio-source-data)，appliedSlot 只代表該區段的持倉異動已套用至該 slot，沒有保證價格或金庫匯率同步。minSlot 等待結束仍可能落後，提款流暫停還可能跳過等待。

1. 列出本次應查範圍及版號，逐區段保留索引證據、讀取上下文、價格及權益更新時間、錯誤與涵蓋範圍。HTTP 成功、陣列為空、已查完已知市場均不能單獨證明完整。indexed=false 按文件記為來源在此錢包無資料，仍要有足夠的範圍與時點依據才能推論確定為空。來源不支援、區段缺失、appliedSlot 未知又無等價證據，皆列缺口。
2. 在有目標 slot 時逐區段比較下限。無目標時記錄實際證據，不捏造「最新」。withdrawTickets 的 stream-held 影響覆蓋，rate-unavailable 影響數量及依賴欄，price-unavailable 影響估值。不同 slot 顯示各自時點和範圍，若足以逐項判定則可報覆蓋完整，但不得宣稱同一快照。對須同時點的衍生值，缺一致性證據就不計算。
3. 用所有可歸屬權益的聯集收錄，核對 KLend 個別帳戶和前端分類，對照每一適用欄位。已知過期、關聯不一致、缺必要參數、未知頁面對照均須記缺口，傳遞到相依欄位。無關欄位仍可讀。價格失效不會令本金歸零。交易有效期不能自動當作畫面資料的保鮮期限。
4. 只在末端由證據歸約。可用事實指可歸屬的有效明細或可獨立證明為空的子範圍，純錯誤、無依據的空陣列與標頭本身均不算。這項部分空集合的細分是提案，應以固定樣本鎖定。

| 覆蓋及必要欄位 | 可用事實 | 結果及使用者所見 |
|---|---|---|
| 已證，零筆 | 已證空集合 | complete，唯一可說「沒有持倉」的情況 |
| 已證，有部位 | 有 | complete，列各組及明細 |
| 任一必要項未證 | 有 | partial，保留確定部分並標出範圍、欄位、原因及重試方法 |
| 任一必要項未證 | 無 | error，只說未能查明並提示重試，不報零筆或無負債 |

例如 A1 和 A2 已查到，A3 所在範圍中斷。顯示「已查到甲市場兩筆，乙市場未查明，仍可能有借款，請重試」。若三筆皆已核對，但 A1 的收益歷史被截斷，則顯示「持倉筆數已核對，A1 全期損益未查明」。兩者的 status 均為 partial，缺口位置不同。

### 定點數與可重現的預期值

比照 vendor/klend/programs/klend/src/state/reserve.rs 的 total_supply、exchange_rate、checked_fraction_collateral_to_liquidity，以及 state/obligation.rs 的 accrue_interest、calculate_amount_with_accrued_interest 和 lending_market/lending_operations.rs 的 refresh_obligation_borrows。

- 以 S = 2^60 表達定點比例。淨流動性 L_sf = 可用原子量 × S + 已借_sf − 協議費_sf − 累計推薦費_sf − 待結推薦費_sf。正常情形的標的數量為 floor(存入憑證原子量 × L_sf ÷ 憑證總供應原子量) ÷ S ÷ 10^標的小數位。使用持倉的分數換算，避免採用整數贖回下捨。協議初始化分支有 1 比 1 規則，不能用來填補缺失的儲備資料。非零持倉搭配不合理的零供應須另報矛盾。
- 借款數量為 floor(帳載借款_sf × 儲備累積因子 ÷ 帳戶累積因子) ÷ S ÷ 10^標的小數位。兩因子同尺度，使用受檢寬整數。舊因子為零、倒退、溢位或不同基準時回報缺口。數量只聲明至因子實際反映的時點，不用本機時間外推。已計息的外部數量不能再次乘因子。
- 手算向量一，儲備可用 1,010,000、已借 250,000、三項費用共 10,000，供應 1,000,000，存入 800,000 憑證，標的 6 位，應顯示 1。向量二，帳載借款 2,000,000 原子單位，因子由 1 變 1.125，6 位，應顯示 2.25。向量三，1 原子單位、9 位，應保留 0.000000001。另測 1 個定點最低位、負損益、同名不同 mint、缺失與真零。
- JSON 保留協議捨入後的精確十進位字串，原始量、比例與單位分離。UI 的縮寫只作顯示，微小非零必須可見且可取精確值。前端來源若只給捨入值，就標明精度，不能宣稱復原完整鏈上精度。

## 8　決策取捨與可組合性

| 設計提案 | 另一條路與代價 | 驗收證據 |
|---|---|---|
| 官方 Portfolio 列範圍，逐項補指標，KLend 另核帳戶與金額 | 單查官方清單成本低，缺全期損益及獨立借款核對。只掃 KLend 會漏掉金庫及流動性。逐協議全自建仍難還原前端口徑 | 前端獨有金庫、鏈上獨有借款、兩者重複及不一致各一例 |
| 綁定讀取後凍結身分，儲存按修訂提交 | 每一步重讀設定易把 A 的結果貼給 B。長時間鎖定設定會阻塞換綁 | 查詢與換綁交錯，兩個寫入者同時確認，只能有一個提交成功 |
| 底層權益與頁面分組分離 | 只存畫面列省去明細，無法核對兩個同市場帳戶。累加所有來源又會把同筆持倉重算 | 來源排列、重複、跨分類及展開再收合不改變權益集合 |
| 共用契約與任務表留在兩個套件 | 逐產品建獨立完整 CLI 易分裂輸出規則。拆成多個服務增加跨進程一致性成本 | 改以腳本替身替換外部任務，組件和報告格式不變 |

全局保證由下列局部保證和接線共同推出，尚待工程驗證。

1. 唯一寫入授權 + 修訂比對 + 不可變目標 + 回覆驗身 → 不會把 A 查成 B。儲存插件若不支援原子條件替換，此項未證。
2. 完整列舉證據 + 每筆歸屬和權益鍵 + 全來源衝突保留 + 缺口單調傳遞 → 沒有證據就不能宣稱查齊。第三方未披露的漏報無法用本機測試排除，完整性的主張限於有契約支持的範圍與時點。
3. 有單位的協議數量 + 逐欄來源與時點 + 單一報告兩種投影 → 同一筆的文字和 JSON 語義相同。若前端收益窗口、欄位或權重尚未對上，畫面等價仍未證。
4. CLI 只裝配唯讀鏈上任務 + 未綁分支不能發出查詢 + 輸入原文不可流向日誌 → 無簽名、無發送、無敏感輸入回顯。以外部請求清單及輸出攔截驗證。

**仍需查證的事。** 地址數及頁籤範圍已裁決。待實證項是完整表頭、特殊產品歸組、APY 期間與權重、損益口徑、各來源網路和資料時效保證。以可公開或獲授權且已去識別的固定樣本核實。未核實不刪欄、不默認 7 日或 30 日、不降低 R6 要求。若官方無法提供完整證據，現有規則下只能保留缺口。延遲、重試預算及額外資料供應商費用沒有給定數字，本案沒有加入付費依賴或主網發布門檻。


---

## 附錄　產品草案原文（保留裁決前的版本）

# Kamino Agent Plugin｜第一階段 CLI 產品計劃

## 問題與目的

同一錢包可在多個 Kamino 借貸市場有部位，同一市場也可有多個獨立借貸帳戶（Obligation）。使用者若只查到其中一個帳戶，可能漏看負債。第一版要讓使用者能核對查的是哪個錢包、每筆存借屬於哪個帳戶，以及這次查詢是否完整。

## 使用者與情境

使用者在終端機直接操作 CLI。以下示例使用虛構測試資料。

1. **綁定地址**。使用者輸入公開地址，CLI 顯示完整地址與網路，說明只供查詢。下次執行仍可查看或解除綁定。
2. **查詢持倉**。使用者執行查詢，無須提供市場名稱或帳戶編號。CLI 先列錢包、網路、資料時間與完整性，再按市場和帳戶列明存借。
3. **更換地址**。CLI 列出新舊地址，經明確確認才替換。單純查詢不會改變綁定。

**完整結果示例**　錢包 A 在兩個市場共有三筆持倉，其中兩筆有借款。實際輸出應提供可核對的地址與讀取時間。

| 市場 | 帳戶 | 存入 | 借入 |
|---|---|---|---|
| 甲 | A1 | 10 SOL | 250 USDC |
| 甲 | A2 | 500 USDC | 無借款 |
| 乙 | A3 | 2 SOL、30 USDC | 0.5 SOL |

若市場乙無法讀取，CLI 顯示「目前只查到市場甲的兩筆持倉。市場乙讀取失敗，可能還有借款，請重試。」不得把兩筆當作錢包總數，也不得把 A2 的存款與 A1 的借款相抵。

## 納入及排除範圍

- **本輪僅交付與驗收 CLI**。Agent Skill 的製作、安裝、調用及整合測試均不在本輪範圍內。所有驗收案例都可在未安裝 Agent 或插件的環境直接執行。
- 綁定是記住查詢目標。建議每個本機使用者設定與網路各保留一個目前地址。綁定不證明所有權，也不授予簽名權。
- 建議「所有持倉」涵蓋指定網路上，所有由該地址直接持有的 KLend 借貸帳戶中仍有存款或借款的部位。以帳戶地址識別一筆持倉，不按代幣、產品標籤或市場合併。包括純存款、槓桿策略所使用的直接持有帳戶及已停止新存款市場的未結清部位。
- 不含空帳戶歷史、錢包閒置餘額、間接持有的金庫底層倉位、獨立流動性部位與獎勵。暫緩多錢包彙總、美元估值、借款能力與清算試算、私鑰管理、交易建立及發送。

## 優先次序

| 次序 | 使用者可以完成的事 | 驗收 |
|---|---|---|
| 1 | 儲存、核對、換綁與解除查詢地址 | R1–R3 |
| 2 | 一次取得跨市場、逐帳戶的存借明細 | R4–R5 |
| 3 | 從 CLI 輸出分辨查詢完整、資料不全及查詢失敗，並採取下一步 | R6–R8 |

三步均為首版必要條件。只有確認查詢涵蓋所有相關帳戶，CLI 才能標示結果完整。

## 驗收條件

| 編號 | 前提與操作 | 判定方式 |
|---|---|---|
| R1 | 在空設定綁定可解碼為 32 位元組的 Solana Base58 公開地址 A，重開 CLI 再查看 | 回傳同一完整地址、網路及唯讀用途。即使無持倉仍可綁定。其他設定或網路不得自動使用 A。 |
| R2 | 已綁 A，分別輸入相同地址、錯誤長度、非法字元、模擬私鑰陣列及新地址 B | 重綁 A 不產生重複紀錄。拒絕無效或敏感輸入且不回顯內容。換綁取消或寫入失敗仍為 A。明確確認並成功後才為 B。 |
| R3 | 未綁定時查詢，或解除後重開再查 | 提示先提供公開地址，無持倉查詢請求，無舊結果。解除只移除本機設定，無鏈上操作。 |
| R4 | 用上表示例，另外加入其他錢包的帳戶、空帳戶、重複回傳的 A1，並將 A3 放在下一頁且市場乙已停收新存款 | 結果恰為 A1、A2、A3 各一次。更換回傳順序或策略標籤仍一樣。不得只查預設市場、第一頁或第一個帳戶。 |
| R5 | 比對含不同小數位、同名不同 mint、極小非零金額、多資產及已累積利息的固定資料 | 每筆保留市場、帳戶、資產 mint、儲備地址、方向和數量。存款以標的資產單位顯示，借款反映資料時點的利息。依已知換算率和利息因子核對預期值，精確值用十進位字串保留。不得把憑證數量當本金或把非零顯示為零。 |
| R6 | 對已綁地址分別模擬完整無部位、完整有部位、部分帳戶解碼失敗、分頁中斷及全面逾時 | 只有完整且零筆可說「沒有持倉」。有可用資料但覆蓋不全回報 partial，指出未查明範圍並保留已知明細。無可用結果回報 error。兩者均提示重試，不得推斷總額或無負債。 |
| R7 | 查詢中切換錢包，或模擬缺少換算資料、資料過期、各市場讀取時點不同 | 結果附實際地址、網路、讀取時間及可用的資料 slot 或範圍。A 的結果不可歸到 B。缺少必要資料或已知過期時標記受影響值及不完整原因，不補零。不同時點不宣稱同一快照。 |
| R8 | 以相同初始設定與測試資料，分別用 CLI 文字及 JSON 模式執行綁定、完整查詢、部分查詢、查詢失敗及解除 | 兩種輸出的綁定狀態、地址、完整性、帳戶集合與存借數量一致，均保留缺漏警示或失敗原因。JSON 可獨立解析且含格式版本。全程無須密鑰、簽名或發送交易。 |

## 限制與驗證

使用本機固定帳戶資料、模擬 RPC 與故障注入驗收。事先列出預期帳戶集合和金額，獨立核對結果。若資料來源無法證明已涵蓋全部相關帳戶，即使所有已知市場都查詢成功，仍須報告覆蓋不明。完整空集合與來源失敗回傳空清單須分別測試。

本機綁定設定不得進入版本庫。工具不得把模擬敏感輸入寫入設定、輸出或日誌。主網實際延遲、供應商限流及與官方介面顯示差異僅供上線後觀察，不作發布門檻。

## 待確認的產品取捨

1. **單一預設地址或多錢包別名**。建議先用單一預設地址，讓每次查詢都有明確對象。若經常切換錢包，可增加別名、列表及指定查詢，不必覆蓋原地址。
2. **KLend 直接持倉或 Kamino 全產品**。建議先做前者，能逐帳戶驗證負債是否遺漏。若要一併呈現 Vault、流動性及其他間接部位，須另定歸屬與消除重複計算的規則。

---

## 9　2026-12-18 實測缺口：範圍確認、五層歸屬與修訂設計（第二輪）

基線：main `bf23589`（PR #18–#22 已合併），工作樹乾淨，實測錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`。2026-12-18 實測確認下列九項缺口；口徑修訂逐條記於 `amendments.md`（A1–A5，append-only），本節記錄其架構歸屬與邊界。此節不新增交易、簽名、私鑰、獎勵或 Omni 覆蓋，也不改變 P0 先於 P1、P2 的次序。

### 9.1　實測缺口與現有實作歸屬

| 缺口 | 實測現象／根因 | 歸屬層與檔案 | 設計處置 |
| --- | --- | --- | --- |
| P0-1 Portfolio 端點 | `PortfolioConfig::default` 為 `https://api.kamino.finance/v1/portfolio`，`Reader::section_url` 拼成 `/mainnet-beta/<wallet>/positions?section=<section>`，逐 8 個 section 送出 8 次 GET，全部 HTTP 404 → missing_section。`--portfolio-url` 只換 base，錯路徑不變。 | plugin 層：`crates/plugins/portfolio/src/{reader.rs,wire.rs,task.rs}`；host 只傳 base URL（`crates/host/cli/src/host/{mod.rs,tasks.rs}`）。 | 預設 base 改 `https://api.kamino.finance`；真正端點 `GET /portfolio/{wallet}` 一次回全部 sections（amendments A2）。URL 由 portfolio plugin 建，host 不拼路徑。 |
| P0-2 Portfolio wire shape | 現時 parser 假設 `sections` 是陣列、records 有 `kind/type`、有 `records` 包裝及 cursor 分頁；真實回應 `sections` 是 key→status 物件 map，持倉在頂層 `lending`…`withdrawTickets` 陣列，record 欄位是 `obligation/market/tag/netValue/ltv/deposits/borrows...`（multiply/leverage 另有 `depositMint/borrowMint`，earn/privateCredit 是 vault shares，staking 是 farm/mint/amount/value，withdrawTickets 是 ticket/reserve/tokenMint/vault/product/collateralAmount/amount/netValue/apy/invalid/createdOn）。 | plugin 層：`portfolio/src/{wire.rs,json.rs,reader.rs,task.rs}`；data 層：共用 `Observation`/`SectionEvidence` 形狀；fixture 在 `fixtures/positions/contracts/`。 | 以真實回應重寫 wire parser 與 section 證據映射；移除分頁/cursor/max_pages 假設，Portfolio 任務改單次請求 → 翻譯 → 終止（amendments A2）。真實回應 fixture 驅動離線 contract test；未知頂層產品 key 保留 supplemental 缺口。 |
| P0-3 預設 RPC | 不帶 `--rpc-url`／`KAMINO_RPC_URL` 時 `HostKlendSource::endpoint` 回 `StopReason::Unsupported`，KLend 零請求；加上 `https://api.mainnet-beta.solana.com` 後掃到 2 個 obligation 並通過 owner/market/layout 驗證。 | host 層：`crates/host/cli/src/host/mod.rs`（`HostConfig::standard`）、`src/main.rs`、host 測試與 README。 | mainnet-beta 預設公共 RPC `https://api.mainnet-beta.solana.com`；flag > env > 預設；devnet/testnet 仍零請求 Unsupported（amendments A3）。KLend 插件不認識端點。 |
| P0-4 Deposit 換算時點 | `klend/src/read.rs` 的 `process_obligation` 對存款要求 `obligation_slot == reserve_slot`，不同即報 `StaleData` 並將 `borrowing.deposit_quantity` 設 Missing(Stale)。兩個未再動帳戶（obligation slot 477622556／471859185）與新 reserve slot（約 483052381）全部 deposit quantity missing。 | plugin 層：`crates/plugins/klend/src/read.rs`（`process_obligation`、存款換算判定）及 klend tests/fixture；口徑在 amendments A1。 | 存款用查詢時 reserve 匯率：`reserve_slot >= obligation_slot` 可換算，只有 reserve 較舊／缺 slot／load 失敗／market 不符才缺口；observation slot/time 取 reserve 匯率時點，account evidence 保留 obligation slot。借款 chronological 規則不變（A1）。 |
| P1-5 Metrics 無預設來源與 query plan 空 | `MetricsConfig::default` base 為 `None`；Metrics 源無請求回 Unsupported；`HostConfig::standard().query_plan.required_metrics_fields` 空，query 永不派發 CollectMetrics；此外現時 metrics URL 路徑是舊 stub（`/borrow/user-and-loans-data/obligation-pnl` 等），真實 API 回 404。 | plugin 層：`crates/plugins/metrics/src/{http_source.rs,lib.rs,task.rs}` 及 fixtures；component 層：`crates/components/positions-query/src/query/session.rs`（`QueryPlan` 欄位需求與派發）；data 層：`ObservationPeriod`；host 層：`HostConfig`/`RealTaskRunner`/`main.rs`。 | Metrics base 改預設 `https://api.kamino.finance`；五類 endpoint 改用官方 OpenAPI 真路徑及真實回應 parser；`QueryPlan` 標準計劃按 equity key 類別給出 required fields 與每欄位 pricing（新增 `ObservationPeriod::Current` 表示 snapshot APY）；非適用 key 不派發、不因 NotProvided 成缺口（A3、A4）。 |
| P1-6 分組、美元估值、LTV、APY 投影與 KLend 去重／衝突 | Portfolio 通了後，真實 rows 需投影到八個 group 與欄位；現時 CLI 在錯誤 wire shape 下分組為空；同一 obligation 若同時由 KLend（EquityKind::Lending）與 Portfolio 的 Multiply/Leverage/Lending 命中，`PositionKey.kind` 不同會列成兩個紀錄；相同值兩來源亦會保留重複 observation。 | plugin 層：`portfolio/src/wire.rs` 欄位翻譯、`terminal/src/render.rs` 投影；component 層：`position-reconcile/src/reconcile/{mod.rs,session.rs}`、`positions-query/src/query/{session.rs,seal.rs}`；data 層：`contracts/positions/field-catalog.json` 與 `Observation` provenance／`ObservationPeriod`；fixtures 與 acceptance tests。 | 真實欄位映射到 catalog：USD/LTV/APY/leverage 由 Portfolio，鏈上 token 數量由 KLend，line 由 mint/reserve/direction 對齊；同 obligation 跨 kind 合併為一個記錄（Portfolio 分類優先）並保留衝突；同 key+line+field 語義值/單位相同合併為一筆並記錄 sources，不同值保留兩筆並列 conflict。catalog 由實測/官方文件證實的欄位升 verified 並依 versions.json 升 page_version；未證 fields 保持 pending（A5）。 |
| P1-7 真實契約測試與主網 smoke | 現有 portfolio/metrics/host tests 全部腳本替身、合成 `records` fixture；URL 404、JSON 形狀不符、stub 未接通都漏檢。 | plugin 層與 host 層 tests、`fixtures/positions/contracts/`；新增 opt-in `tests/mainnet_smoke.rs`。 | 真實 2026-12-18 回應錄製成 contract fixtures（來源 URL、擷取時間、HTTP status 寫入 manifest）；離線 replay tests 斷言真實路徑、shape、欄位值與 URL 無 404；另加 `#[ignore]` 的 opt-in 主網 smoke（env gate；不進 CI、不作發布門檻）。 |
| P2-8 bind 文字輸出 | `render.rs::status_summary` 不分 `CommandKind`，bind/view/unbind 都印 `Status: complete` 及 `Result: complete — no positions found in the verified scope.`。 | plugin 層：`crates/plugins/terminal/src/render.rs` 及 render tests；不改 report 狀態模型。 | `status_summary` 依 `report.command` 與 binding state 分型：Bind/Rebind 報綁定結果、ViewBinding 報目前綁定、Unbind 報已解除、Query 才使用持倉措辭；文字/JSON 共用同一 report，JSON schema 不變。 |
| P2-9 README | README 未說明三個 endpoint flags、`KAMINO_*` env、預設值與僅 mainnet。 | 文件：`README.md`（可輔以 host usage 字串）。 | 補 flags／env／預設／覆寫優先序／mainnet-only／無默換／smoke 使用說明；與程式預設逐項一致。 |

### 9.2　修訂後的五層邊界與共用宣告

| 層 | 保留／新增的宣告與責任 | 不可出現 |
| --- | --- | --- |
| kernel | 不改；既有 `machine!`/`data!` 仍負責狀態表與邊界形狀 | 具體 endpoint、欄位名、產品分支 |
| data | 新增 `ObservationPeriod::Current`（snapshot 比率期間）；`Observation` 增加可序列化的來源集合（主來源＋同值佐證來源的 `SourceRef`，用以去重並保留出處；衝突仍保留兩筆）；`contracts/positions/*` 更新已證欄位的 unit/source/verification 及 page_version（A5）。其餘資料形狀沿用。 | 行為、HTTP 詳細、URL 拼接、完整性判定 |
| components | `positions-query`: `QueryPlan` 以「key 類別 → 必要 metrics 欄位與每欄位 PricingBasis」表達標準查詢計劃；query session 按 key 選取並派發，避免對不適用 key 派發；`position-reconcile`: 同 obligation 跨 kind 合併、同值 provenance 合併、衝突保留與 group count；`positions-query/seal`: 依真實 section evidence 歸約，`indexed:false` 且 appliedSlot/evidence 齊全可證空；`wallet-binding` 不變。 | endpoint/路徑、HTTP、插件型別、重試與時鐘、`p0-*` 字樣 |
| plugins | `portfolio`: 單次 `GET /portfolio/{wallet}`、真實 wire parser（sections map、頂層 8 arrays、errors/timestamps/section證據）、八類 record→catalog 欄位映射及 observation key/line，移除分頁狀態與 cursor；`klend`: 存款查詢時 reserve 匯率與 slot 時序判定（借款規則不變）；`metrics`: base 預設、五類真端點與真實 response parser、每欄位期間/品質/缺值、快取同 URL+read_at；`terminal`: 按 command 分型文字摘要；`store`/`rpc` 不改（rpc 插件仍通用）。插件互不命名、不依賴 host。 | 其他插件／host 型別、整體完整性判定、查詢計劃、產品分組決策 |
| host | `HostConfig::standard`: 三個 mainnet 預設 base、flag/env 覆寫、查詢計劃帶標準 metrics 要求；`RealTaskRunner` 只按值注入真實 HTTP/RPC 埠；非 mainnet 零請求；既有表外 timeout/retry/backoff 不變；`main.rs` usage/解析與 README 對齊。 | 業務規則、wire 欄位解析、URL path 拼接、狀態機中的等待／重試 |

**不新增 crate、不改 plugin 對外 schema 概念，也不把新的欄位解析推到 host。**

### 9.3　三個關鍵資料流（修訂後）

1. **Portfolio**：Host 交 `PortfolioReadRequest(target, sections)` → portfolio 任務以凍結 target 與設定 base 建唯一 `GET {base}/portfolio/{wallet}` → 解析頂層 `sections` map 及八個 arrays → 逐 section 產 `SectionEvidence`（indexed/appliedSlot/時間/errors/stream-held）及逐 record `Observation`（真實欄位映射）→ 單次 HTTP 成敗歸約為 terminal class。舊分頁/cursor 狀態不再存在，缺少 section key／errors／HTTP 非 2xx／shape 不符皆為缺口。
2. **KLend deposit**：掃描得到 obligation（last_update_slot、owner、market、deposits/borrows）→ 逐 reserve `get_account` 得 reserve（slot、market、mint decimals、流動性/供應）→ 存款以 `certificate_atoms × L_sf / supply` 換算，前提 `reserve_slot >= obligation_slot`（不再要求相等）；observation.slot/data_time 用 reserve 時點，account evidence 保留 obligation slot。借款仍按累積因子 chronological 換算。
3. **Metrics / 投影**：query session `FieldRequirement`（key 類別→欄位＋period/currency）派發到 metrics → metrics 以真端點（`/v2/kamino-market/.../pnl`、`/kvaults/...`、`/v2/strategies/.../pnl`、`/strategies/.../metrics`）查詢並以真實 response 映射欄位/品質/期間 → observation 併入 dataset → reconcile 合併同 obligation 跨來源記錄、同值 provenance 去重、異值衝突並列 → seal 產生唯一 Report → terminal 文字/JSON 依 command 投影。

### 9.4　局部保證與可組合性（新增驗收）

1. **端點正確性**：Portfolio 與 Metrics 的 URL、HTTP method、query 參數由 plugin 純函數產生；離線 contract fixture 以真實回應鎖定 path/shape；host 測試斷言沒有舊 stub 路徑（`/v1/portfolio`、`/borrow/user-and-loans-data/obligation-pnl`、`/earn/vault-data/vault-metrics` 等）被呼叫。
2. **存款時點**：存款換算只依賴 `reserve_slot >= obligation_slot`、reserve 已驗 owner/market 與精確定點公式；不以「slot 不同」當 stale，也不以本地時間外推；同一 obligation 在兩個 slot 的測試資料有固定手算答案。
3. **欄位與期間**：真實 response 的欄位→catalog field id/unit/quality/period 有對照表；`UnknownPeriod`、`pending`、`null`、`absent`、`unavailable`、`truncatedHistory`、`notApplicable` 各自保留，不默認期間、不補零；標準 query plan 對每類 key 的 required fields 與 pricing 可被測試列舉，且不會向不適用 key 派發。
4. **去重與衝突**：同 obligation 跨來源（KLend Lending + Portfolio Multiply/Leverage/Lending）只出現一個 PositionRecord；同 key+line+field 只在 value/unit 相同時合併並保留來源集合，不同值必定保留兩個 Observation 與 ConflictingObservation/Issue，不以最後一筆覆蓋。
5. **輸出與命令語義**：bind/view/rebind/unbind 的文字摘要只能描述綁定，不得出現 positions/no positions 措辭；文字與 JSON 共用同一 Report；JSON schema 仍可解析且有版本。
6. **離線可重現**：所有預設 CI tests 不連網、不依賴本機時間或真實憑證；主網 smoke 是 ignore 的 opt-in 觀察，不作發布門檻。

### 9.5　已明確不變的邊界

- R1–R8 的唯讀、綁定凍結、完整性三分（complete/partial/error）、精確十進位、不補零、不簽名不送交易不變。
- 只支援 mainnet-beta；devnet/testnet 不默換主網。
- 兩個 Rust 套件維持五層目錄結構（kernel/data/components/plugins/host），既有 plugin 公共邊界（任務狀態機、session/handle、輸入輸出型別）不被 host 直接繞過。
- 主網實際延遲、供應商限流、畫面登入後逐筆 parity、Omni 與未映射產品仍屬待觀察／待證，不因本次契約測試通過而宣稱全覆蓋。
