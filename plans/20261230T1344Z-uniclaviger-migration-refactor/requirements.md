# uniclaviger 全面搬遷與重構｜需求與驗收

## 問題與目的

uniclaviger 已具備完整功能（錢包綁定、持倉查詢與歸併、倉位四個寫入動作、跨鏈橋 CCTP V2 九個命令、獨立 Signer Host、CLI 與 skills），但同一決策散落在多層：例如「查不到交易後誰決定重送」在 Host、元件與 plugin 三處各有重送計數；資料格式、報表判斷、准入政策與效果入口也各有 Partial 重複。目的是按 architecture-design-methodology 最佳實踐（四元、五層、essential／accidental、每個公開操作一台 task machine、typed outcomes、host 單一 writer／now、無 universal contract layer、無相容層）完成逐步搬遷與清退，使 uniclaviger 成為粉本設計。**本次是搬遷與重構，不是行為變更**：對外可觀察行為凍結，決策歸屬收斂到唯一 owner。

## 使用者與情境

- 命令行使用者（含其他 agent 經由 Skills 操作）：命令、輸出、錯誤與退出碼必須與現行一致。
- 簽名服務使用者（其他命令與腳本）：sign/control socket 協議、v1/v2 槽、event 能力、權限與稽核不變。
- 維運與稽核者：既有 plans、contracts、fixtures、歷史紀錄與 persistence schema 全部保持可讀、語意不變。

## 納入範圍

- 綁定（bind、view/show、unbind/clear）、查詢（query、positions）、倉位四個動作（deposit-collateral、withdraw-collateral、repay、borrow）及其預覽／執行／追蹤。
- 跨鏈橋（routes、quote、prepare、approve、burn、receive、status、resume、reattest、inspect／inspect transfer）與其預覽／記錄／查證。
- 獨立 Signer Host（serve、unlock、lock、status、v1/v2 簽名、event-account 配置／簽用／撤銷、control 通道）。
- 層歸屬搬遷：kernel／data／components／plugins／host 目錄內的決策收斂、舊 path／re-export／delegate／shim／dual path 同片清退、最後撤銷 task-contract crate（24→23）。
- 文件、AGENTS maps、docs、skills、plugin manifests 與 scripts 的同步更新。

## 排除範圍

- 不新增鏈、資產、命令、旗標、wire 版本、持久 schema、外部服務、簽送政策或重送政策。
- 不改公開 CLI 文法、help、別名、錯誤先後、輸出格式、退出碼、digest 格式、TTL、上限、端點預設與環境變數優先次序。
- 不做跨檔崩潰 exactly-once、主網真實簽送／到帳、公共服務可用性等未證承諾。
- 不恢復已停用的舊 v1 TTY 確認途徑或可執行舊路徑。

## 優先次序

1. 行為不回歸與知識庫 oracle 保留（R1–R5）。
2. 決策唯一 owner 與方法論硬不變量（R6–R7）。
3. 逐片清退與最後撤銷 task-contract（R8–R9）。
4. 文件、maps、skills 同步與工程可重跑驗證（R10–R11）。

## 編號驗收條件

| R# | 驗收條件（可逐條判定） | 工程驗證方向 |
|---|---|---|
| R1 | 所有現有 CLI 命令的別名、help/version、旗標組合、空白與錯誤先後、環境與預設優先次序、退出碼與 stderr 規則，以及 `cli-output/v1`、`tx-output/v2`、`bridge-output/v1` 文字與 JSON 輸出（精確數值、null、原因、stepResult、transferStatus、submitted 三態）與現行逐字一致。 | 原 acceptance／compatibility／fixtures 測試不改期望值全部通過；文字與 JSON 同源断言維持。 |
| R2 | 錢包綁定與持倉查詢語意不變：換址須同意、指定錢包不改綁定、範圍隔離、條件 CAS、查詢目標固定、歸併鍵與衝突、缺口與空集合區分、封報完整度與排序、負值與未知期間語意、catalog 五份檔案格式與內容原樣。 | 原 binding／query／reconcile／seal／data 測試與原 replay／mutation 斷言保留並通過。 |
| R3 | 倉位四個動作行為不變：預設與 `--simulate-only` 同等、可執行成功模擬存預覽、SimulationOnly 不存不交 digest、`--execute` 與 `--confirm-digest` 缺一不可、digest 域 `kamino-write-confirmation/v2`、TTL 300,000 ms 與 `now ≥ expiresAt` 過期、`position-previews/v2` 跨程序 lock＋CAS one-time claim、簽前重算重模擬且簽後只追蹤原簽名、追蹤最多三次查詢與最多兩次同 bytes 重送、異 bytes 零重送、協議配置、放行市場／儲備／feed 完整字面前綴與既有範圍／stale／Farm 拒绝分支不變。 | 原 position／digest／wire／output／preview store／tracking 測試與 fixtures 向量保留並通過；boundary 與零效果斷言保留。 |
| R4 | 跨鏈橋行為不變：四條雙向 native USDC 路線、金額與費限、Standard/Fast 與 iris 預設、approve 只准精確額度且足額跳過、無 ATA 拒絕、digest 域 `uniclaviger-bridge-confirmation/v1`、TTL 300,000 ms、`bridge-previews/v1` 不可變＋`bridge-transfers/v1` 指標與歷史（supersede、CAS）、簽名與 event 各一次、不確定送達不重燒不重簽、status/resume/reattest 共用同一答案、多候選需明示 `--message-id`、已消耗未入帳待核、Iris 等待 300,000 ms／5 s 與步狀態 3 次／500 ms、無自動 receive。 | 原 bridge 全部 sut／fixtures／status／resume／reconcile／fault 測試不改期望值通過；零重送斷言維持。 |
| R5 | Signer 行為不變：v1 單 Solana 槽與 v2 `solana_ed25519`／`evm_ecdsa` 獨立槽、sign 與 control 通道分離、idle 300 s 與失敗冷卻 5 次／30 s、檔案變動與信號鎖定、目錄 0700 與檔／socket 0600、owner 與 peer UID、frame 上限、mlock／zeroize、event 只限該筆 burn 且 300,000 ms 後清除、CLI 不依賴 OpenSSL／Signer control、稽核與報表不留秘密或完整已簽交易。 | 原 signer engine／e2e／keychain／event／boundary 測試保留並通過。 |
| R6 | 方法論硬不變量成立：每個公開 component／plugin 操作有自己的 task machine（states／events／permits／typed outcomes／具名失敗），只有 task machine 是外部入口，純判斷私有且在 owner 同 feature；kernel 不含業務詞；data 只記 facts（無 status／lifecycle／derived judgement）；component 不命名、不直接驅動 plugin；plugin 不互相依賴；host 是唯一 global state 持有者、唯一 writer、唯一 now／randomness／request-id 入口；排程（時間、次數、退避、冷卻）不入 task machine state set；失敗分類歸 owner、retry/recover/stop 歸 Host；無 universal contract layer、無相容層／shim／dual path。 | 可見性與依賴掃描、compile_fail／boundary／public_surface 測試、task machine 宣告完整性檢查（無 open 漏格）、bounded exhaustive walker、純函數窮舉／proptest、fake clock 與 scripted doubles 實跑。 |
| R7 | 每個切片內只搬一個決策，同片完成 caller／測試／文件／maps 改接，並刪除該責任的舊判斷、舊 `pub use`、delegate、預設 fallback、別名、雙寫與失責 module／Cargo 邊；不先建空殼，不保留第二入口；未搬的獨立責任留原位；共用值與仍有效功能（如 signer v1、legacy 解碼）不誤刪。 | 每片 diff 核對無殘留舊 path／re-export／shim（源碼掃描與邊界測試）；grep／公開面檢查；merge 後逐片重跑原業務測試與結構斷言。 |
| R8 | 依 architecture.md 切片順序完成全部 32 片（含交叉約束），最後撤銷 `crates/components/task-contract` 並從 workspace 移除（24→23），無任何集中 task 描述符或替身留下；各先前片已撤走其中相應項。 | workspace manifest 與 crates 樹核對 23 members；原 task-contract 測試按主題散入 K／D／各 owner／H 現有測試後仍通過；公開面掃描無 TaskKind／TaskSignature／TaskContract／WriteAuthority 集中登記。 |
| R9 | 不新增 crate、不新增持久 schema 或欄位、不改既有檔案名稱／版本／目錄格式；保留原輸入、wire、歷史紀錄的唯一現役解析入口；歷史 v1 與 legacy 交易解碼仍可讀且不可執行已停用路徑。 | Cargo.toml／Cargo.lock／schema／store 目錄掃描；舊格式 fixtures 回讀與歷史拒絕測試。 |
| R10 | 文件與邊界消費者同步：root `AGENTS.md`、受影響 crate `AGENTS.md`、`docs/{architecture,knowledge-base-index,development,cli,bridge,security,agent-plugin,position-output-migration,position-scope,position-stale-farm}.md`、`docs/signing/`、README 與十二份 skills、install／skill scripts、plugin manifests（`.claude-plugin`、`.codebuddy-plugin`、`.muse-plugin`、`plugin.json`、`package.json`、`.agents/plugins/marketplace.json`）同步更新；branch_map_rust.py --diff 差異按實際入口重判、圖表更新、未驗者明示；不得新增或縮減對外 skill 集合。 | branch_map_rust.py --diff 與圖表渲染檢查；validate-agent-plugin.py、fixture 驗證腳本、docs 斷言測試與 keychain helper 測試通過；skill／manifest 清單比對。 |
| R11 | 全部整合後工程閘門通過：`cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`；結構斷言同步更新為同等嚴格的新實體與數量（不得刪測試或放寬）。任何同一輸入的矛盾斷言隔離回報，不自行放寬驗收。 | 主任於整合樹獨立重跑四項閘門與受影響切片 Verify；矛盾項另列未證與選項。 |

## 限制與非功能要求

- 驗收只用工程可判定方法（自動測試、fixture／模擬／沙盒、fake clock、scripted doubles、主任獨立重跑）；不得要求董事長或真實使用者親自使用軟件，mainnet_smoke 維持 opt-in。
- 全部依賴離線可用（vendor／既有 lockfile），不新增依賴或服務。
- 每片必須可獨立驗收；無法維持原業務斷言的衝突先回報，不先降級。

## 未決問題

無。原稿 §10 亦列「無」。
