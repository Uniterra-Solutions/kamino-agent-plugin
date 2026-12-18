# 20261217T1514Z-wallet-positions 修訂紀錄

本檔只追加，不覆寫既有條目。每條註明生效時間、來源、修訂對象及影響。

## 2026-12-18T15:30:46Z — 主網實測缺口後的架構與口徑修訂

來源：董事長透過董事長辦公廳主任下達的實測缺口清單（2026-12-18，錢包 `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`）。本次不新增產品範圍；只修正實作與原獲批口徑不一致之處，並把新確認的契約寫入設計。實作任務見 `tasks.md` 第二輪 T10–T16。

### A1　存款換算時點（修訂 R5、R6、R7 的存款換算判定）

原架構 §7 以「存入憑證原子量 × 查詢時淨流動性 ÷ 憑證總供應」計算標的數量，但實作把 obligation slot 與 reserve slot 必須相等當成存款可換算的前提，對未再動的 obligation 與較新的 reserve 誤判 `stale_data`。2026-12-18 實測錢包 `Cv4Yf4…9zo9r` 的兩個 obligation slot（477622556、471859185）與 reserve slot（約 483052381）不同，兩個帳戶的 `borrowing.deposit_quantity` 全部缺值。

修訂後的存款口徑（Kamino cToken 語義）：

- 存入數量以查詢當下的 reserve 淨流動性與憑證總供應換算：obligation 的 cToken 憑證餘額 × reserve 查詢時匯率。obligation slot 只代表該帳戶上次更新位置；reserve slot 代表換算匯率時點，兩者不必相等。
- 可換算的最低時點條件是 reserve 已載入、program owner / market 關聯正確，且 `reserve_slot >= obligation_slot`（或兩者皆有 slot 且可在時間上排序）；`reserve_slot > obligation_slot` 是正常情形，不得判 stale。若 `reserve_slot < obligation_slot`、任一方沒有 slot，或 reserve 讀取失敗／market 不符，仍記相應缺口且不補零。
- 存款 observation 的 `slot` 與 `data_time` 取 reserve 的資料時點（匯率時點）；帳戶證據仍保留 obligation slot 與時間。報告的 `slot_range` 保留各來源 slot 範圍，文字與 JSON 不得把兩者宣稱成同一快照。
- 借款換算不變：借款利息因子仍須 chronological（`reserve_slot >= obligation_slot`），因子倒退、溢位或時點不可排序仍報 `stale_data`／缺口。

### A2　Portfolio API 真實端點與回應契約（取代原 reader 的分區段分頁假設）

- 預設 base URL 為 `https://api.kamino.finance`（不含舊路徑 `/v1/portfolio`）；真實端點為 `GET https://api.kamino.finance/portfolio/{wallet}`，一次回應全部八個 section（lending、multiply、leverage、liquidity、earn、privateCredit、staking、withdrawTickets）。`--portfolio-url` / `KAMINO_PORTFOLIO_URL` 只覆寫 base URL；wallet path 由 portfolio plugin 依查詢目標附加。
- 真實回應頂層是物件：`timestamp`（ISO-8601）、`sections`（以八個 section 名稱為 key 的物件 map，每項有 `indexed`、`positionsRefreshedOn`、`pricesRefreshedOn`、`errors`、`appliedSlot`）、以及頂層八個產品陣列（`withdrawTickets` 亦在頂層）。沒有 `section` 單一物件、沒有 `records` 包裝、沒有 cursor / hasNextPage / 分頁契約，亦沒有回應內 `wallet` 欄位；wallet 身分由凍結查詢目標及請求 URL 綁定。
- section 證據：`indexed`、`appliedSlot` 直接映射；`positionsRefreshedOn` / `pricesRefreshedOn` 的 ISO 時間解析成 timestamp；`errors` 的已知 code 映射為 `RateUnavailable` / `PriceUnavailable` / `StreamHeld` / 相應缺口，非空未知 errors 不得靜默當成功。回應 200、section 存在、`appliedSlot` 有值且無 errors 時，`indexed:false` 依官方文件表示該錢包在該 section 沒有資料，可作為已證空集合（仍需保留 section 證據）；缺 section key、缺 appliedSlot、errors 或 HTTP 失敗均為缺口。
- 原 `max_pages` / cursor / 分頁中斷的 Portfolio 流程不再適用；Portfolio 插件狀態機移除分頁狀態，改為單次請求、翻譯八個 section、終止分類。未知頂層產品 key 仍保留為 supplemental 缺口，不靜默丟棄。
- 必須以真實 2026-12-18 回應錄製的 contract fixture（`fixtures/positions/contracts/`）作離線回放測試；舊的合成 `sections` 陣列 fixture 不再代表真實契約。

### A3　預設主網端點（修訂原「無內建預設」的 Host 設定）

- `HostConfig::standard()` 對 mainnet-beta 使用三個明確預設：RPC `https://api.mainnet-beta.solana.com`、Portfolio base `https://api.kamino.finance`、Metrics base `https://api.kamino.finance`。
- 覆寫優先序：CLI flag（`--rpc-url`、`--portfolio-url`、`--metrics-url`）> 環境變數（`KAMINO_RPC_URL`、`KAMINO_PORTFOLIO_URL`、`KAMINO_METRICS_URL`）> 上述預設。空白的 flag/環境變數不覆寫成空端點；非 mainnet-beta（devnet/testnet）仍回報 `UnsupportedNetwork`，在送出任何 HTTP/RPC 前終止，絕不默換主網。
- 預設 RPC 只為讓不帶參數的 CLN 查詢可用；連線失敗、逾時、429、截斷仍按原規則成為缺口，不改用其他端點。

### A4　Metrics 真實端點、預設來源與標準查詢欄位（修訂 P 的欄位補讀規則）

- Metrics base 預設 `https://api.kamino.finance`；`--metrics-url` / `KAMINO_METRICS_URL` 覆寫 base。Metrics 任務對 mainnet 逐欄位查真實 API，非 mainnet 零請求回報 unsupported。
- 端點路徑以官方 OpenAPI／2026-12-18 實測為準（舊的 `/borrow/user-and-loans-data/obligation-pnl`、`/earn/...`、`/liquidity/...` 等 stub 路徑全部移除）：
  - obligation PnL：`GET /v2/kamino-market/{market}/obligations/{obligation}/pnl`（`useStakeRate` optional）；
  - vault PnL：`GET /kvaults/users/{wallet}/vaults/{vault}/pnl`；
  - vault metrics：`GET /kvaults/vaults/{vault}/metrics`；
  - liquidity user PnL：`GET /v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`；
  - strategy metrics：`GET /strategies/{strategy}/metrics?env=mainnet-beta`。
- 回應欄位對齊真實契約：obligation PnL 讀 `usd`、`invested`、`accountingVersion`、`status`、`reasons`、`truncatedHistory`；vault PnL 讀 `totalPnl.{usd,sol,token}` / `totalCostBasis` / `queuedValue`；vault metrics 讀各 `apy*` / `apyTheoretical` / `apyActual` 與明細欄位；liquidity user PnL 讀 `totalPnl.{usd,sol,a,b}` / `totalCostBasis`；strategy metrics 讀 `profitAndLoss`、`sharePrice`、`totalValueLocked`、`apy` / `kaminoApy` 與 token 明細。缺欄位、null、partial、unavailable、truncatedHistory、未知期間不可補零或默認。
- 觀測期間：obligation PnL / vault PnL / liquidity user PnL 的 totalPnl 為 since-inception（截斷時以 truncatedHistory 限制）；vault metrics 的 `apy` / `apyTheoretical` 為 current snapshot 比率，另有 `apy7d`…`apy365d` 明確窗口；strategy metrics 的 APY 同理只在來源明確聲明時採用。資料層新增 `ObservationPeriod::Current` 代表 snapshot 比率，標準查詢計劃按欄位指定期間，不把 `Unknown` 默認成其他期間。
- 標準 `QueryPlan` 不再把 `required_metrics_fields` 留空，也不再對所有 key 廣播同一份欄位清單：query 組件按 equity key 類別選擇標準 metrics 補讀清單（例如 obligation Multiply 的 `multiply.pnl`、Earn 的 `earn.pnl_usd`/`earn.apy`、Liquidity 的 `liquidity.strategy_pnl`/`liquidity.yield_rate`/`liquidity.rewards_apy`），並以每欄位的 pricing basis 派發；非適用的 key 不被派發，也不因 NotProvided 變成缺口。真正 pending 的欄位仍保持 pending，不發明數字。

### A5　真實欄位驗證狀態與 contract fixture（修訂 P 的未證項）

- `contracts/positions/field-catalog.json` 中可由真實 2026-12-18 API 文件與錄製回應證實的欄位，更新其 unit、source endpoint、verification.status 與 note；未能由真實樣本證實的欄位（如前端額外欄、部分 total_earned/pnl 定義、Omni、logged-in parity）仍保持 pending。任何 field catalog 變更依 `versions.json` 規則更新 `page_version` 與 reference_date；JSON schema version 如無破壞性輸出變更則保持 `cli-output/v1`。
- 所有真實回應 fixture 放 `fixtures/positions/contracts/`，每個檔附來源 URL、擷取時間、HTTP status 與去識別／公開資料說明；測試只作離線 replay，不連網。主網 smoke test 是 opt-in、被 ignore、不進 CI，只作上線後觀察，不作發布門檻。
- 相同 obligation 由 KLend 與 Portfolio 同時觀察時：語義值、單位與 line 相同才合併為一筆並保留來源集合（provenance）；不同來源同一欄位值不同保留兩筆觀察並列 conflict；Portfolio 的 Multiply/Leverage 與 KLend 的 Lending 同一 obligation 以 Portfolio 的分類為顯示分組，合併成一個帳戶紀錄，不重複列帳。合併與衝突規則留在 position-reconcile 組件，插件只交出來源觀察。
