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

