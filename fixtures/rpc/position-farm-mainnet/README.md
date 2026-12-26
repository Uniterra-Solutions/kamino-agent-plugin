# stale／Farm 主網唯讀補採（2026-12-26）

主任依 item 329 董事長批准方案 1（stale 刷新＋既有已委託抵押 Farm 同步、只模擬）對公開端點 `https://api.mainnet-beta.solana.com` 進行一次唯讀補採；無 signer、無金鑰、無簽名、無送出、無 `getSignatureStatuses`。本目錄只固化證據與校正向量，不改 T29/T28/T37/T38 原件，也不把 T29 舊批與本批拼接。

## 原件（`raw/`，照抄不改）

- `raw/farm-batch-capture.json`（原作者檔 `farm-batch-capture.json`，SHA-256 `c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6`）：4 個唯讀 JSON-RPC exchanges（`getGenesisHash`、`getSlot`、`getProgramAccounts`、最後一個 `getMultipleAccounts`）。GPA context slot S=`486184375`；最後 GMA 請求 24 個地址、`minContextSlot=F=486184375`，回覆 context slot B=`486184378`（B≥F，B−F=3、B−S=3 ≤32 slots），24 個回覆帳戶全部非 null，含 owner／executable／lamports／完整 base64 bytes。
- `raw/farm-batch-summary.json`（原作者檔 `farm-batch-summary.json`，SHA-256 `bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2`）：只作導覽，**不是預期值**。其 `obligation.borrowAmountSf = 7533136453079928267` 只是 offset 1296 完整 u128 的低 64 位，不能當本金；完整值見 `expected-corrected.json` 的十進位字串 `1511607529512508577549771`。摘要亦沒有 F 值與完整 Farm 解碼。

## 校正證據（`expected-corrected.json`）

- 由 `raw/farm-batch-capture.json` 最後一筆 GMA 回覆原始 bytes 獨立解碼（不依賴 home 路徑、不連網、不以 production KLend/Farms 解碼器作 oracle；摘要衍生欄位不作預期）。原始檔與摘要的 SHA-256 均在 `manifest.json`。
- 三個 stale 位元為 `111`：obligation offset 24 byte=1、USDC reserve offset 24 byte=1、cbBTC/debt reserve offset 24 byte=1。USDC reserve last_update_slot=`486184378`（=B，同槽）且 price_status=`0`；cbBTC reserve last_update_slot=`486182715`（B−1663 slots，跨槽）且 price_status=`63`。Clock 40 bytes：slot=`486184378`、Unix 秒=`1798285377`。
- obligation offset 1296 完整 u128 `borrower_amount_sf` = `1511607529512508577549771`（十進位字串；高 64 位非零），低 64 位 = `7533136453079928267`，只作截半反例；offset 128 deposit amount = `1091015138`，borrow factor = `1158347237423544001`，borrow timestamp = `1796440665`。
- Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH` 在同一 B 解出四筆 spot／TWAP：USDC index 13（age 11s，floor scaled 2^60 = `1152727248862535768`）與 456（age 20s，`1152737498334711723`），cbBTC index 175（age 25s，`56727461430314482385666`）與 462（age 37s，`56661555551182352309603`）；四筆均在各自 max age 內且 TWAP 偏離檢查通過（USDC 300 bps、cbBTC 1000 bps，不等式 `abs(spot−TWAP)×10000 < spot×bps`）。
- 利息輸入：obligation last_update_slot=`477622556`、last_update_timestamp=`1796440665`（距 B Clock `1844712` 秒／`8561822` slots）；USDC reserve cumulative factor=`1521791097693486533`（last_update_timestamp=`1798285377`，age 0s）；cbBTC reserve cumulative factor=`1158492194747761225`（last_update_timestamp=`1798285016`，age 361s）。
- PDA 向量：USDC UserState = Farms program `FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr` 下 seeds `[b"user", USDC FarmState JAvn…, obligation FWNc…]` → `4jbTo8HdSv6Wc2z6svcn7cj3eC2R8HA7uPoHQWaaXyEp` bump `254`（不能用 wallet 當 seed）；market authority = KLend program `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` 下 seeds `[b"lma", market 7u3He…]` → `9DrvZvyWh1HuAoZxvYWMvkf2XCzmpGgHqrMjyDWpmo` bump `248`。
- Farm／UserState 實測（owner=Farms、executable=false）：
  - USDC UserState `4jbT…`：920 bytes、discriminator `48b155f94ca7ba7e`；offset 16 = farm_state `JAvn…`，offset 48 = owner wallet `Cv4Y…`，offset 80 delegated byte=`1`，offset 408 active stake u128=`1091015138`（可表 u64，且等於 obligation deposit amount），offset 472 bump=`254`，offset 480 delegatee=`FWNc…`。
  - USDC FarmState `JAvn…`：8336 bytes、discriminator `c666d84a3f42a3be`、delegated byte=`1`、delegate authority = market authority `9Drv…`、total staked u128=`42700903494541`、total staked with interest u128=`42700903494541`（兩欄一致）。
  - cbBTC FarmState `9Cin…`：8336 bytes、同 discriminator、delegated byte=`0`、delegate authority = market authority `9Drv…`、total staked 與 total staked with interest 均=`63195860310`（兩欄一致）。
  - FarmState authority PDA：offset 7288 = `[b"authority", farm_state]` under Farms program，offset 7320 bump；USDC FarmState → `FdaqkxQdSJtvpAMmc2jjv6cCM2C3X8hoRBbtdazBTtBJ` bump `252`，cbBTC FarmState → `5AYJzd1Ao7XJF4nUC7UE9GAuA6BFzK7rBcUoXc5Y3kec` bump `254`。
  - Farms program 帳戶：owner BPFLoaderUpgradeab1e…、executable=true、len=36；FarmState/UserState 皆非 executable。
- 24 個 GMA 帳戶順序、角色、null=false、owner、executable、lamports、bytes 長度與 SHA-256 全列於 `manifest.json`；`position_farm_capture.rs` 逐項核對原始 bytes 與本目錄校正向量，並以反例確認 seed、byte、順序、hash、長度、owner、discriminator、null、stale 位元與截半 u128 篡改都會被識別。舊 T29 capture 只有 21 帳戶，雖有兩個 collateral FarmState 指標，但沒有 Farms program／payer wallet／USDC UserState 等必要角色，不能充當本補採。
