# Kamino Agent Plugin｜CLI 架構驗收與任務提案

配合 20261217T1514Z-wallet-positions 架構設計。依董事長裁決，一個本機設定和網路只綁一址，換綁前確認，對齊 Portfolio → Positions 的全部持倉及適用欄位。以下用 P 表示這一項追加裁決，不重新編號 R1–R8。這是設計估算，未派工。路徑為預計寫入範圍，驗證命令供實作後執行，尚無這些測試目標。

## 工程次序

T1 集中定義跨任務契約並驗證可用，之後 T2–T8 七項可並行，各自只寫自己的實作和測試。T9 組裝與聯合驗收。T1 先建立模組宣告、可編譯的空實作位置與所有套件依賴，後續功能任務各自填入，無須競改模組清單或鎖檔。未知畫面欄位需先以樣本釐清，不以任務完成數代替產品驗收。

| R 或裁決 | 實作與驗證任務 | 獨立判定依據 |
|---|---|---|
| R1 | T1、T2、T8、T9 | 重開保持完整地址，同機其他設定及網路為空，不查鏈也能綁 |
| R2 | T1、T2、T8、T9 | 同址無寫入，新地址確認後才生效，取消及提交前失敗保留原值，敏感樣本不出現在檔案、輸出或日誌 |
| R3 | T1、T2、T7、T9 | 未綁、已解除時查詢次數為零，沒有舊結果 |
| R4 | T1、T3、T4、T6、T9 | 指定資料恰為 A1、A2、A3 各一次，跨頁、停收、其他錢包、標籤重排及重複不改變集合 |
| R5 | T1、T4、T6、T9 | 手算 1、2.25、0.000000001 與定點邊界，逐明細核對 mint、reserve、方向及單位 |
| R6 | T1、T3、T6、T7、T8、T9 | 完整空、完整非空、部分失敗、完全失敗及無法證明覆蓋的空清單分別有固定預期 |
| R7 | T1、T2、T3、T4、T5、T6、T7、T9 | 換綁交錯、過期、價格異步、缺參數及不同 slot，驗證每筆歸屬、時點及原因 |
| R8 | T1、T8、T9 | 同一初始設定和來源，兩種模式語義一致，JSON 可獨立解析，無簽名或送交易 |
| P | T1、T3、T4、T5、T6、T7、T8、T9 | 四組畫面欄名、七區段及提款單逐筆對照，每個欄位可追溯來源和單位，未知不當零 |

## T1　共用宣告和預期樣本

- Requirements: R1–R8、P
- Contract: yes
- Contract inputs: plans/20261217T1514Z-wallet-positions/requirements.md、董事長兩次裁決、既有 Cargo.toml 與 vendor/README.md、官方契約
- Contract outputs: 下表全部
- Depends on: none
- Files: 根目錄 Cargo.toml、Cargo.lock、crates/{cli,core}/Cargo.toml、crates/core/src/lib.rs、crates/cli/src/lib.rs、下表路徑、crates/core/tests/contracts.rs。只在本階段初始化其餘模組空檔
- Done when: 宣告可匯入，正反樣本與所有任務替身均可用。每列頁面清單有適用條件、單位及核對來源。未驗證的畫面欄位明列待核，不能以空白清單冒充驗收成功
- Verify: cargo test --locked -p kamino-agent-core --test contracts

| 唯一定義位置 | 輸出與寫入權 | 讀取任務 |
|---|---|---|
| crates/core/src/kernel/ | machine!、data!，缺格、不可達、重複目標及型別拒絕檢查 | T2–T9 |
| crates/core/src/data/ | Scope、Binding、Revision、QueryTarget、PositionKey、Observation、Coverage、Report、錯誤與結果分類 | T2–T9 |
| crates/core/src/contracts/ | 抽象任務宣告、輸入輸出、條件寫入、外部取證、欄位需求、流程結果。Host 唯一取得共用寫入授權 | T2–T9 |
| contracts/positions/ | 畫面欄位版本、來源對照、設定與 JSON 版本、缺值及單位定義 | T2、T3、T5–T9 |
| fixtures/positions/ | 合成資料、可公開去識別樣本、手算答案、故障表、預期事件序列 | T2–T9 |

## T2　綁定及本機一致性

- Requirements: R1、R2、R3、R7
- Contract: no
- Contract inputs: T1 的設定、條件寫入、輸入確認與目標契約
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/binding/、crates/cli/src/store/、crates/cli/tests/binding.rs
- Done when: 取得單一綁定或變更提案。對 A→B 同時 A→C、解除再重綁、舊版本、損壞設定及提交中斷逐次驗狀態，舊確認不能覆蓋新值
- Verify: cargo test --locked -p kamino-agent-cli --test binding

## T3　跨產品資料讀取

- Requirements: R4、R6、R7、P
- Contract: no
- Contract inputs: T1 的取證、區段、權益鍵及故障樣本
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/portfolio/、crates/cli/tests/portfolio.rs
- Done when: 七區段及提款單可各自回傳明細與證據。缺區段、未知產品、同步落後、失效票及待提款流暫停時保留已知資訊，錯誤不可被空陣列吞掉
- Verify: cargo test --locked -p kamino-agent-cli --test portfolio

## T4　KLend 帳戶列舉及金額

- Requirements: R4、R5、R7、P
- Contract: no
- Contract inputs: T1 的帳戶證據、精確數量、手算向量與模擬 RPC
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/klend/、crates/cli/tests/klend.rs
- Done when: 跨市場核對 owner、帳戶、儲備與金額。無效布局、利率倒退、溢位及跨時點不可證資料有明確缺口。無 f64 或交易指令依賴於數值路徑
- Verify: cargo test --locked -p kamino-agent-cli --test klend

## T5　補讀畫面指標

- Requirements: R7、P
- Contract: no
- Contract inputs: T1 的欄位版本、權益鍵、金額與比率口徑
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/metrics/、crates/cli/tests/metrics.rs
- Done when: 輸入指定身分與欄位，交回損益、收益率及計價證據。歷史截斷、負數、零值、無定義、未知期間和局部失敗各有預期答案
- Verify: cargo test --locked -p kamino-agent-cli --test metrics

## T6　歸屬、去重與前端欄位對照

- Requirements: R4、R5、R6、R7、P
- Contract: no
- Contract inputs: T1 的權益鍵、欄位清單、資料矛盾及缺口模型
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/reconcile/、crates/core/tests/reconcile.rs
- Done when: 產出唯一明細及顯示分組。排列、重複、同名不同 mint、雙來源同帳戶、金庫底層借款、待提款及同一份額已質押皆不錯算。未映射欄位要能被測試查出
- Verify: cargo test --locked -p kamino-agent-core --test reconcile

## T7　查詢與完整性任務

- Requirements: R3、R6、R7、P
- Contract: no
- Contract inputs: T1 的任務結果、凍結目標、證據、缺口與報告
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/query/、crates/core/tests/query.rs
- Done when: 固定輸入只產生一份報告。用腳本機器逐步窮舉成功、中斷、未知、取消與遲到結果。空集合、時點與缺口符合判定表
- Verify: cargo test --locked -p kamino-agent-core --test query

## T8　終端輸入與兩種輸出

- Requirements: R1、R2、R6、R8、P
- Contract: no
- Contract inputs: T1 的唯讀命令、確認、安全錯誤、頁面與 JSON 格式
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/terminal/、crates/cli/tests/terminal.rs
- Done when: 同一報告投影成文字及單一 JSON 文件，精確金額、欄位狀態與警示一致，無效輸入、解析器錯誤與提示均不洩漏原文
- Verify: cargo test --locked -p kamino-agent-cli --test terminal

## T9　Host 組裝與驗收

- Requirements: R1–R8、P
- Contract: no
- Contract inputs: T1 全部宣告、T2–T8 的任務實作
- Contract outputs: none
- Depends on: T1、T2、T3、T4、T5、T6、T7、T8
- Files: crates/cli/src/main.rs、crates/cli/src/host/、crates/cli/tests/wiring.rs、crates/cli/tests/acceptance.rs
- Done when: Host 替身只斷言順序、傳值與唯一寫入權。另以離線 CLI 樣本核對 R1–R8 和 P。所有前端適用欄位有對照依據，不能用固定回傳未知通過正常樣本。未證項逐項報告
- Verify: cargo test --locked -p kamino-agent-cli --test wiring --test acceptance

## 驗證深度與發布證據

先用小模型枚舉 2 個網路、2 個地址、1 次查詢期間 1 次並行變更、0–2 頁、0–2 個有關帳戶、1 次重複或亂序回答、各邊界 1 次故障。分機器走到各自終態或同等狀態，記錄每條可達邊及未走到的格。等價鍵包含目標、已消耗的回答、已知身分集合及缺口，不可只按階段剪枝。R4 的三帳戶另以規格固定案例核對。額外以排列與重複性質測試擴大數量，以刪掉最後一頁、顛倒借款因子、清掉缺口、漏一個頁面欄位的變異確認測試會失敗。所有時間使用可控時鐘，不靠 sleep 或真主網。

完成後在專案根目錄執行 cargo fmt --all -- --check、cargo check --workspace --locked、cargo clippy --workspace --all-targets --locked -- -D warnings、cargo test --workspace --locked。保留各測試數目、欄位差異表、未證項與失敗樣本。實際主網延遲與即時畫面數值漂移僅作觀察，離線固定資料的欄位覆蓋與正確性必須可重現。

---

## 第二輪　2026-12-18 實測缺口修補（T10–T16，依 P0→P1→P2）

對應 `amendments.md` A1–A5 與 `architecture.md` §9。此輪不變更版本號；除 A5 的 page_version（field catalog 有變更時依 `versions.json` 升）外，不改任何 manifest/schema 版本。每個 PR 只做一個可獨立驗收的主題，P0 先合併、P1 其後、P2 最後；預設測試全程離線，真實 API 回應只作錄製 fixture replay，主網 smoke 只作 opt-in ignore 測試。

### 真實 API contract fixture 規格（T10、T13、T15 共用）

- 目錄：`fixtures/positions/contracts/`；每個 fixture 一個檔，命名 `<source>-<endpoint>-<date>.json`（例如 `portfolio-wallet-2026-12-18.json`、`metrics-obligation-pnl-2026-12-18.json`），並有 `manifest.json` 記錄 `source_url`、`http_status`、`captured_at`（UTC）、`endpoint`、公開錢包／公開地址說明、是否去識別；不存任何密鑰或認證 headers。
- fixture 內容是 2026-12-18 從 `https://api.kamino.finance` 實測回傳的原始 JSON shape（不手改成合成的 `records` 陣列）；必要時只做去識別（公開錢包與公開鏈上地址可保留並註明），不得改欄位名、巢狀結構或值型別。
- 測試以固定 `HttpTransport` 回放 fixture，並斷言真實 URL path/query、HTTP 2xx、parser 欄位、section/record 數量、缺值/錯誤碼映射；同時斷言不含舊 stub 路徑（`/v1/portfolio`、`/mainnet-beta/.../positions`、`/borrow/user-and-loans-data/obligation-pnl`、`/earn/...`、`/liquidity/...`）。

### T10　Portfolio 真實端點與 wire 契約（P0-1、P0-2）

- Requirements: 實測缺口 P0-1、P0-2（amendments A2）
- Contract: no（插件外部任務宣告形狀不變；移除已廢 pagination/cursor 屬 plugin 內部狀態）
- Depends on: none
- Files: `crates/plugins/portfolio/src/{lib.rs,reader.rs,wire.rs,json.rs,task.rs}`、`crates/plugins/portfolio/tests/**`、`fixtures/positions/contracts/portfolio-wallet-2026-12-18.json`、`fixtures/positions/contracts/manifest.json`、受影響的 host live replay tests、README 中 Portfolio 端點說明（最終文件由 T16 收斂）
- 內容:
  - `PortfolioConfig::default` base `https://api.kamino.finance`；`section_url` 改為單一 `GET {base}/portfolio/{wallet}`；刪除 `max_pages`/cursor/next_cursor/分頁中斷的舊路徑與無用結果類別；Portfolio 任務狀態機調整為單次請求→翻譯/檢查 sections→終止分類（不把新需求塞進舊分頁狀態）。
  - 真實 wire：頂層 `timestamp`（ISO-8601 → Timestamp）、`sections` map（八 key；`indexed`、`positionsRefreshedOn`、`pricesRefreshedOn`、`errors`、`appliedSlot`）、頂層八個 arrays；錯誤碼 `klend-withdraw-ticket-rate-unavailable`→RateUnavailable、`klend-withdraw-ticket-price-unavailable`→PriceUnavailable、`klend-withdraw-ticket-stream-held`→StreamHeld，其他非空 errors 保留為缺口；`indexed:false` + `appliedSlot` + 無 errors 可證該 section 空；缺 key/缺 appliedSlot/HTTP 失敗/shape 不符為缺口。回應無 `wallet` 欄位，不以 body wallet 猜配。
  - 八類 record 翻譯：lending/multiply/leverage 用 `market`+`obligation`（tag→classification、netValue→USD、ltv→Ratio、netApy/baseApy/farmRewardsApy/assetYieldApy→APY 欄位、leverage→multiply.leverage、deposits/borrows token objects→line 及 USD/quantity；multiply/leverage 的 depositMint/borrowMint 保留）；earn/privateCredit 以 vault（+product_label/name）為 key，tokenMint/symbol/vault name/amount/netValue/shares；liquidity 以 strategy+shareMint 為 key，shares/netValue/tokenA/tokenB objects；staking 以 farm+mint 為 key，amount/value/symbol；withdrawTickets 以 ticket 為 key，reserve/tokenMint/vault/product/collateralAmount/amount/netValue/apy/invalid/createdOn；未知頂層產品保留 supplemental 缺口。
- Done when: 真實 fixture 離線 replay 得到 8 個 `SectionEvidence`（2 個 lending obligations，其餘 indexed:false 但有 appliedSlot 的 section 證空）、所有欄位 observation 有正確 key/unit/line/source，舊 URL/分頁/合成 records 假設及測試全部移除；HTTP 404/500/429/timeout 與 section errors 都被歸為 gap 而不是空。
- Verify: `cargo test --locked -p kamino-agent-plugin-portfolio`（含 contract replay、failure injection、public surface、contract）

### T11　預設主網 RPC 端點（P0-3）

- Requirements: 實測缺口 P0-3（amendments A3）
- Contract: no
- Depends on: T10（共用 host live replay 測試檔，避免重複改寫；可改為同一 host PR 前置）
- Files: `crates/host/cli/src/{main.rs,host/mod.rs,host/tasks.rs}`、`crates/host/cli/src/host/rpc.rs`（如有需要只加常數）、`crates/host/cli/tests/{acceptance.rs,wiring.rs}`、README 使用說明（最終文件由 T16 收斂）
- 內容: `DEFAULT_MAINNET_RPC_URL = https://api.mainnet-beta.solana.com`；`HostConfig::standard()` 的 rpc_url 設為此預設；flag > `KAMINO_RPC_URL` > 預設；空白覆寫不覆蓋成空；devnet/testnet 仍零請求 `UnsupportedNetwork`；預設 RPC 失敗不默換其他端點。
- Done when: 不帶 `--rpc-url`/env 的 mainnet query 會向預設 URL 送出 KLend RPC；devnet/testnet 仍零請求；舊「missing endpoint is unsupported」測試改為預設端點與明示覆寫測試；host config/CLI 測試齊。
- Verify: `cargo test --locked -p kamino-agent-host`

### T12　存款換算時點修訂（P0-4）

- Requirements: 實測缺口 P0-4（amendments A1）
- Contract: no
- Depends on: none（可與 T10 並行；只改 klend 與其 tests）
- Files: `crates/plugins/klend/src/read.rs`、`crates/plugins/klend/src/tests/**`、`crates/plugins/klend/tests/**`、對應 fixtures
- 內容: 存款換算移除 `obligation_slot == reserve_slot` 要求；保留 reserve 已載入、program/market owner 驗證、`reserve_slot >= obligation_slot` 時序檢查；`reserve_slot > obligation_slot` 可換算，observation slot/data_time 取 reserve 時點，account evidence 保留 obligation slot；借款 chronological 規則不變；`reserve_slot < obligation_slot`、缺 slot、reserve 失敗仍為相應 gap 非零。
- Done when: 實測般 obligation slot 477622556/471859185 與 reserve 483052381 的 fixture 存款成功換算成精確標的數量（手算向量）；兩者相等仍成功；reserve 較舊/缺值/market 錯仍缺；借款倒退仍 stale；無 f64、無新 host 端點邏輯。
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

### T13　Metrics 真端點、預設來源與標準查詢計劃（P1-5）

- Requirements: 實測缺口 P1-5（amendments A3、A4）；P1-7 的真實 metrics fixture 由本任務提交，smoke 在 T15
- Contract: yes（`data/shared` 新增 `ObservationPeriod::Current`；component `QueryPlan` 的 metrics requirement 形狀變更；plugins metrics/portfolio 外部任務宣告保持不變）
- Depends on: T10、T11
- Files: `crates/data/shared/src/{shapes.rs,contracts.rs}`（型別/期間）、`crates/components/positions-query/src/query/{session.rs,query_task.rs}`、`crates/plugins/metrics/src/{lib.rs,http_source.rs,task.rs}`、`crates/plugins/metrics/tests/**`、`crates/host/cli/src/{main.rs,host/mod.rs,host/tasks.rs}`、`fixtures/positions/contracts/metrics-*-2026-12-18.json`、`fixtures/positions/contracts/manifest.json`
- 內容:
  - `MetricsConfig::default` base `https://api.kamino.finance`；`--metrics-url`/`KAMINO_METRICS_URL` 覆寫；mainnet-only、非 mainnet 零請求。
  - 五類真端點與 parser：obligation PNL（`/v2/kamino-market/{market}/obligations/{obligation}/pnl`，`usd`/`invested`/`accountingVersion=2`/`status`/`reasons`/`truncatedHistory`）、vault PNL（`/kvaults/users/{wallet}/vaults/{vault}/pnl`，`totalPnl`/`totalCostBasis`/`queuedValue` 多幣別）、vault metrics（`/kvaults/vaults/{vault}/metrics`，`apy`/`apyTheoretical`/窗口 apy 與明細）、liquidity user PNL（`/v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`，`totalPnl`/`totalCostBasis` 多幣別）、strategy metrics（`/strategies/{strategy}/metrics?env=mainnet-beta`，`profitAndLoss`/`sharePrice`/`totalValueLocked`/`apy`/`kaminoApy`）。所有舊 stub 路徑和舊 response 欄位測試移除。
  - 期間/品質：新增 `Current` 表示 vault/strategy snapshot APY；obligation/vault/liquidity total PnL 用 `SinceInception`；truncatedHistory/partial/unavailable/null/absent/notApplicable 保留品質與 gap；不得默認 Unknown 期間或補零；obligation `accountingVersion != 2` → 缺口。
  - 標準 query plan：不再只是一個全域 `required_metrics_fields`；按 equity key 類別列出 required metrics 與每欄位 pricing（例如 Multiply obligation→`multiply.pnl`［Usd/SinceInception］；Earn vault→`earn.pnl_usd`［Usd/SinceInception］、`earn.apy`［Ratio/Current］；Liquidity strategy→`liquidity.strategy_pnl`［Usd/SinceInception］、`liquidity.yield_rate`［Ratio/Current］、`liquidity.rewards_apy`［Ratio/Current］；Lending/Portfolio 已有 APY 由 Portfolio 欄位供應），非適用 key 不派發、不因 NotProvided 變成缺口；保留既有 pending 欄位明示不發明。
- Done when: 真實 fixture replay 覆蓋五個端點成功、品質/缺值/期間/HTTP 404/429/timeout；預設配置會實際派發 required metrics（以 scripted transport 斷言 URL/欄位/pricing）；非適用 key 零 metrics 請求；workspace 無 `UnknownPeriod` 默認或舊 stub URL。
- Verify: `cargo test --locked -p kamino-agent-plugin-metrics -p kamino-agent-component-positions-query -p kamino-agent-host`

### T14　真實欄位投影、分組與 KLend 去重／衝突（P1-6）

- Requirements: 實測缺口 P1-6（amendments A5）
- Contract: yes（`Observation` 增加同值佐證來源集合；`contracts/positions/field-catalog.json` 更新已證欄位；必要時依 versions.json 升 page_version；Report JSON 保持可解析）
- Depends on: T10、T13
- Files: `crates/data/shared/src/shapes.rs`（Observation provenance）、`contracts/positions/{field-catalog.json,source-map.json,versions.json}`、`crates/plugins/portfolio/src/wire.rs`（如 T10 未定案的欄位對照補齊）、`crates/plugins/terminal/src/render.rs` 及 tests、`crates/components/position-reconcile/src/**`、`crates/components/positions-query/src/query/{seal.rs,session.rs}`、`crates/host/cli/tests/acceptance.rs`、fixtures
- 內容:
  - 以真實 fixture 驗證 lending/multiply/leverage/earn/privateCredit/liquidity/staking/withdrawTickets 的所有可映射欄位：USD（netValue、tokens value、staking value、ticket netValue）、LTV/maxLtv/liquidationLtv、APY（netApy/baseApy/farmRewardsApy/assetYieldApy 及 metrics PnL/APY）、quotes/多 mint/同名不同 mint；catalog 已由真實 API/文件證實者升 verified、unit/source/note 對齊，未證者保持 pending；page_version 按 versions.json 規則更新（若 catalog 有變）。
  - PositionKey/record 規則：KLend Lending 與 Portfolio Lending 同 obligation 同 key 合併；Portfolio Multiply/Leverage 與 KLend Lending 同 obligation（同 market+obligation）合併為一個 PositionRecord（Portfolio section 分類優先，保留 KLend 鏈上數量欄位）；同 key+line+field 若 value/unit 相同（精確 decimal 比較）合併一筆並記錄所有來源（provenance），若不同保留兩筆 Observation 並列 ConflictingObservation/Issue；不以 last-wins 覆蓋。
  - 投影：group 按八類+supplemental、position_count 只在該組可證完整時顯示；文字與 JSON 輸出所有欄位（含 exact decimal/ratio 百分比/缺值原因/衝突）一致；測試覆蓋全部八組、USD/LTV/APY、KLend/Portfolio 同值去重、值衝突分列、同名不同 mint、pending/deposit USD/borrow USD。
- Done when: 真實 Portfolio fixture + KLend fixture 端到端報告：2 個 lending obligations 各自只有一個紀錄（鏈上 deposit_quantity 與 Portfolio USD/LTV/APY 共存），8 組投影正確，同值兩來源只一個 observation 且 sources 含兩者，矛盾值兩筆+conflict issue，pending 欄位不冒充 verified。
- Verify: `cargo test --locked -p kamino-agent-component-position-reconcile -p kamino-agent-component-positions-query -p kamino-agent-plugin-terminal -p kamino-agent-host`

### T15　真實 API contract tests 與可選主網 smoke（P1-7）

- Requirements: 實測缺口 P1-7；fixtures 已由 T10/T13 提交
- Contract: no
- Depends on: T10、T13
- Files: `fixtures/positions/contracts/**`（manifest/完整性與 shape check tests 可在此新增）、`crates/plugins/portfolio/tests/contract.rs`/`record_replay.rs`、`crates/plugins/metrics/tests/contract.rs`/`http_source.rs`、`crates/host/cli/tests/acceptance.rs`、新增 `crates/host/cli/tests/mainnet_smoke.rs`
- 內容:
  - 離線 contract suite：以真實 fixtures 驗證 Portfolio 單一 URL／sections map／8 arrays、Metrics 五個端點 URL/query/shape/欄位；assert 無舊 stub path；fixture manifest 驗 capture metadata；fail-closed 缺 fixture/壞 shape。
  - Opt-in 主網 smoke：`#[ignore = "requires network; ..."]` test，受 `KAMINO_RUN_MAINNET_SMOKE=1`（及可選 `KAMINO_SMOKE_WALLET`）控制；用真實 `ureq` transport 對一個公開錢包執行查詢，只斷言 HTTP 200、可解析、無舊 URL/404、報告不為 SettingError，不設延遲/數值 parity 門檻；預設 `cargo test` 不執行、CI 不執行，不作發布門檻；README/doc 說明運行方式（T16 完成文件）。
  - 加入 regression guard：任何測試/程式不得再出現舊 stub URL 字串（以 grep/AST 或常數測試檢查），防止之後重生 stub。
- Done when: 預設 `cargo test --workspace --locked` 全過且完全不連網；`cargo test -p kamino-agent-host --test mainnet_smoke -- --ignored` 只作手動 opt-in 並清楚 skip/報錯；fixture manifest 與 replay 一致；CI 不含網路。
- Verify: `cargo test --locked --workspace --all-targets` 及文件化的 opt-in smoke 命令

### T16　bind 輸出分型與 README 端點文件（P2-8、P2-9）

- Requirements: 實測缺口 P2-8、P2-9
- Contract: no
- Depends on: T11、T13、T14（文件與已定案預設一致）
- Files: `crates/plugins/terminal/src/render.rs` 及 `src/render/tests.rs`、`README.md`、`crates/host/cli/src/main.rs` usage 如需要
- 內容:
  - `status_summary(report)` 依 `CommandKind`（Bind/Rebind/ViewBinding/Unbind/Query）與 binding state 分型：bind/rebind/view/unbind 只描述綁定/解除結果，不得出現 positions/no positions/scope empty 措辭；Query 保留既有 complete/partial/error 持倉措辭；JSON 輸出不變（只文字修正）。加測試覆蓋所有 CommandKind 與 bound/unbound/cleared/rebind/error。
  - README 補：`--rpc-url`/`--portfolio-url`/`--metrics-url`、`KAMINO_RPC_URL`/`KAMINO_PORTFOLIO_URL`/`KAMINO_METRICS_URL`、預設值、覆寫優先序、mainnet-only、非 mainnet 零請求、Portfolio 真實端點 `/portfolio/{wallet}`、Metrics 五個真端點、主網 smoke 的 opt-in 命令、未證項目；與程式/預設逐字一致。
- Done when: bind 文字輸出不再含 `Result: complete — no positions found...`；五個 CommandKind 文字測試全過；README 的每個 endpoint/env/default/flag 有對應測試或 grep 檢查；JSON schema 無破壞。
- Verify: `cargo test --locked -p kamino-agent-plugin-terminal -p kamino-agent-host`

### PR 拆分、依賴與驗收（P0 → P1 → P2）

| PR | 任務 | 優先 | 範圍與 crate | 依賴（base） | 獨立驗收（PR 必跑） | 涉及的 contract / fixture |
| --- | --- | --- | --- | --- | --- | --- |
| PR1 | T10 | P0 | Portfolio plugin 真端點＋真實 wire parser＋八 section/record 翻譯；移除分頁 | main（與 T12 並行；PR2 依 PR1） | `cargo test -p kamino-agent-plugin-portfolio`；真實 Portfolio fixture replay；無舊 URL/分頁 | 真實 `portfolio-wallet-2026-12-18.json` |
| PR2 | T11 | P0 | Host 預設 RPC URL、flag/env 覆寫、非 mainnet 不變 | PR1（host acceptance 檔） | `cargo test -p kamino-agent-host`；預設 URL/覆寫/零請求 | host config/CLI tests |
| PR3 | T12 | P0 | KLend 存款查詢時匯率與 slot 時序判定 | main（可與 PR1 並行） | `cargo test -p kamino-agent-plugin-klend`；slot 477622556/471859185 換算向量 | klend fixtures + amendments A1 |
| PR4 | T13 | P1 | Metrics 真端點/預設/期間；QueryPlan 每 key required metrics；data `Current` 期間 | PR1、PR2 | `cargo test -p kamino-agent-plugin-metrics -p kamino-agent-component-positions-query -p kamino-agent-host` | 真實 metrics 5 端點 fixtures + manifest |
| PR5 | T14 | P1 | 真實欄位投影/八組、同 obligation 去重/同值 provenance/衝突、catalog 更新與 page_version | PR1、PR4 | `cargo test -p kamino-agent-component-position-reconcile -p kamino-agent-component-positions-query -p kamino-agent-plugin-terminal -p kamino-agent-host` | catalog/source-map/versions + 端到端 fixtures |
| PR6 | T15 | P1 | 真實 API contract suite、舊 URL guard、opt-in 主網 smoke | PR1、PR4 | `cargo test --workspace --locked`；opt-in ignored smoke 手動命令 | manifest + smoke test |
| PR7 | T16 | P2 | bind 文字摘要分型、README flags/env/defaults | PR2、PR4、PR5 | `cargo test -p kamino-agent-plugin-terminal -p kamino-agent-host`；README 一致性 | 無 schema 變更 |

**執行順序**：P0（PR1/PR3 可並行 → PR2）全部合併後才開始 P1（PR4 → PR5 → PR6）；P2（PR7）最後。每個 PR 自己都必須通過 workspace 閘門（fmt、check/clippy -D warnings、test）及自己的 Verify；PR 描述列出對應 T/requirements（P0-1…P2-9）及測試結果。
