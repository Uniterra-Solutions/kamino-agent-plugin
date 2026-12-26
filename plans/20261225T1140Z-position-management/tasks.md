# 工程任務與逐步 CLI 驗收

路徑簡寫及契約見 [architecture.md](architecture.md)。以下為規劃，未派工。每個 T 各一名 worker、一個 PR，開 PR 者負責到可合併。主任獨立完成最後驗收。Files 是唯一可寫範圍，花括號逐項展開，未存在者為擬新增。可讀共用 fixture，不改別人的檔案。各項先交反例，再交通過證據，Verify 的新 target 由各該 PR 提供，必須實際執行非零測試。所有命令在 repo 根目錄，離線 cache 須預先備妥。

**合併與驗收順序**。先 T01 鎖舊路，再 T02–T05 凍結宣告和離線替身。T06–T12 可按依賴並行，T13–T16 各自完成一個操作。T17 為唯一負責 Rust 模組登記的短接線 PR，按 C0、C1、C2、C3、C4 五個可建置 commit 提交，逐步驗收 CLI，不得 squash 成一次開放。各操作 PR 先在 K 的專屬測試 target 編譯同一份私有模組，T17 只接入經測試的來源。T18 確認簽送，T19 文件與手動觀察，T20 主任驗收。前一 CLI 步失敗便停止開放後一步。未接通操作明確拒絕，不得回模擬成功。測試授權只能在隔離測試組裝，正式未批准版無 runtime 放行開關。

### T01 封住舊 CLI 及 Host 送出路徑（R7、R8、R12、R13）
- Contract: yes
- Contract outputs/inputs: 舊 WriteHostRequest → 不可取得簽送效果的拒絕結果。保留既有 request/outcome 形狀，提供重用的失敗與次序案例。
- Depends on: 無
- Files: H/src/host/write.rs、H/tests/{write_acceptance,write_wiring,legacy_write_lock}.rs
- Done when: 在讀 signer、詢問或 RPC 前封閉舊 run_write，移除可達舊 run_execution。不讓 TTY、單 digest、直接呼叫或 URL 覆寫放行。舊命令二進位成功案例不可繼續用真實入口測無 signer 拒絕，以免 T17 開通模擬後外連。舊「必簽」和「無 signer 必拒預覽」案例轉成舊路拒絕與可重用的離線向量，保留 query 零 write 的斷言，後續正向與錯誤軌跡逐一移到 T13–T18。測試不得因拒絕提前返回就聲稱模擬成功。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test legacy_write_lock --test write_acceptance --test write_wiring`

### T02 凍結 v2 資料、列舉與編譯輸入（R2–R6、R10–R15）
- Contract: yes
- Contract outputs/inputs: PositionRequest、Action、Mode、Snapshot、Plan、Quote、Risk、Receipt、Record、Error、Report。新增兩種 InstructionKind 與 S 私有共用編譯輸入。
- Depends on: T01
- Files: D/src/{lib,write,position}.rs、D/tests/position_data.rs、S/src/compile.rs、Cargo.toml、Cargo.lock、H/Cargo.toml、F/Cargo.toml、U/Cargo.toml
- Done when: 把跨界值域、欄位、optional 及版本一次凍結，私有建構防止零、MAX、錯單位及非法狀態。保留舊 WriteOperation::ALL 與 tx-output/v1。S exhaustive match 與 enum 同步，只接受固定 KLend program。只在確有需要時於此集中登記 URL 解析、nonce 與安全檔案依賴，更新鎖檔並查 CLI 無 OpenSSL。
- Verify: `cargo test --locked --offline -p kamino-agent-data -p kamino-agent-plugin-solana-tx`，`cargo check --locked --offline --workspace --all-targets`

### T03 宣告任務與寫入權，補齊邊界檢查（R1、R7、R8、R11–R13、R16）
- Contract: yes
- Contract outputs/inputs: T02 的資料 → planner、模擬、預覽存取、確認、簽送、追蹤、投影的 I/O 與 authority。
- Depends on: T02
- Files: A/src/contracts.rs、A/tests/{contracts,public_surface,position_contracts}.rs、H/tests/boundaries.rs
- Done when: task-contract 仍只有 contracts 宣告。驗 StoreBindingTask 唯一 HostExclusiveSharedWrite，PreviewStoreTask 唯一 HostExclusivePreviewWrite。只允許指定 Sign/Submit。檢查 C/K/S/X/F/U/J/Q 正常依賴，新增路徑無跨 plugin、下層時鐘、Host 純業務 helper 或 machine! 排程詞。T18 遷移前既有 prepare_sign_request 呼叫不得增加。保留舊負例。
- Verify: `cargo test --locked --offline -p kamino-agent-component-task-contract`，`cargo test --locked --offline -p kamino-agent-host --test boundaries`

### T04 解析、模式、單端點及輸出契約（R6–R9、R15）
- Contract: yes
- Contract outputs/inputs: argv、環境候選 → 受檢請求與單一 endpoint 或語法錯誤。PositionReport → 文字或 tx-output/v2。
- Depends on: T02
- Files: U/src/{lib,task,position_input,position_output}.rs、U/tests/{public_surface,write_projection,position_cli}.rs、contracts/position/tx-output-v2.schema.json、fixtures/transactions/position-output.json
- Done when: 舊 `U/src/render/write.rs` 僅供 v1。四指令、help、輸入互斥、完整 64 hex 配對、數字上下界與 >2^53、明示地址、URL 首個非空無效不降級均有矩陣。v2 單一輸出、空值原因、錯誤下一步、敏感值以及 0/1/2 對應可檢查。讀命令不套用寫入解析規則。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-terminal --test position_cli --test write_projection --test public_surface`

### T05 建立離線替身與獨立檢查器（R1、R6–R16）
- Contract: yes
- Contract outputs/inputs: 既有 H/tests/write_acceptance.rs、write_wiring.rs 與 fixtures → 共用腳本、trace、CLI harness 輸入和斷言，預設未宣告呼叫立即失敗。
- Depends on: T02
- Files: H/tests/position_support/{mod,rpc,clock,signer,wire,store}.rs、H/tests/position_harness.rs、fixtures/rpc/position-script.json、fixtures/transactions/position-wire.json
- Done when: 同時替換讀取與交易 transport，禁用 Portfolio/Metrics、外部連線、真實設定及真 signer。固定 clock/slot/hash/nonce、假 sleeper、temp store、臨時 Unix socket 和執行期測試 key。獨立解 shortvec、signature、v0、keys、indices、data、lookup、尾隨 bytes，故意傳裸 message、錯 signer、額外呼叫均被抓。提供跨程序共享 temp root，不能只有同一記憶體。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_harness`

### T06 完整讀取與端點隔離（R1、R9、R14）
- Contract: no
- Contract outputs/inputs: 已選 endpoint 與 K 帳戶要求 → confirmed 帶 slot 的完整掃描與一致帳戶批次。
- Depends on: T03、T04
- Files: Q/src/{lib,task,exchange,position_read}.rs、Q/tests/{public_surface,position_read}.rs、H/src/host/rpc.rs、H/tests/position_endpoint.rs
- Done when: 新讀取 task 支援完整掃描、批次與 context 下限，確認主網，拒絕中斷、混網、錯 slot、無效 URL、重導及靜默 failover。交易專用 transport 可完整注入，429／逾時有上限。既有 query 端點、回應形狀和重試測試不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-rpc`，`cargo test --locked --offline -p kamino-agent-host --test position_endpoint --test acceptance --test wiring`

### T07 v0 編譯、反解與本機驗簽（R10、R12、R14）
- Contract: no
- Contract outputs/inputs: PositionPlan、blockhash → 經核對的 message 與 message digest。message、signature → SignedTransaction。
- Depends on: T03
- Files: S/src/{lib,task,codec,decode,sign,position}.rs、S/tests/{public_surface,position_codec}.rs
- Done when: 重用 T02 編譯核心，驗唯一 payer/signer、允許的 program/kind/主指令數、長度與解碼同一性。1232 通過、1233 拒絕，錯公鑰、錯 bytes、錯簽或額外 signer 均不能產生可廣播交易。舊向量不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-solana-tx`

### T08 修正模擬封包、費用及送出 RPC（R7、R9、R10、R12、R13）
- Contract: no
- Contract outputs/inputs: 單一端點、message 或 frozen signed bytes → simulation receipt、fee、height、send/status 分類。
- Depends on: T03、T05
- Files: X/src/{lib,rpc,task,tests,position}.rs、X/tests/{public_surface,position_rpc}.rs
- Done when: simulate 傳完整含零占位交易，getFeeForMessage 只傳 message。getBalance 移入具名任務，核租金、必要 post accounts、context、err 與錯誤分類。提交 maxRetries=0，核對回傳簽章與狀態數目，逾時與未查到不等於失敗。以獨立向量驗請求與所有負例。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-tx-submit`

### T09 原預覽與單次 claim（R7、R11–R13）
- Contract: no
- Contract outputs/inputs: PreviewRecord、expected revision、Host 注入時間 → create/load/claim/recordSignature/outcome。
- Depends on: T03
- Files: F/src/{lib,task,preview}.rs、F/tests/{public_surface,preview_store}.rs
- Done when: 私有目錄、檔案權限、鎖、CAS、原子落盤與重開可讀。兩程序競逐只有一方成功，損毀、版本不合、symlink、中途失敗、已 claim 重啟都不放行。未知保留可查 signature，binding bytes 不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-store`

### T10 確認與執行決策機器（R1、R6–R8、R10–R15）
- Contract: no
- Contract outputs/inputs: 凍結的 request、原紀錄、plan、receipt、離散時鐘與效果答案 → 下一個 task 要求或唯一 terminal report。
- Depends on: T03、T04
- Files: C/src/{lib,position_task,position_policy,position_digest,position_execution}.rs、C/tests/{public_surface,position_machine}.rs、fixtures/transactions/position-digest.json
- Done when: v2 canonical 規格有獨立定值向量，逐欄突變、299999/300000 ms、倒時、限額相等與超一單位均驗。每個機器全格與可達路徑驗證，失敗不得忽略 advance 結果。模擬無簽送邊，簽前換 hash 強制重模擬，簽後無回簽邊。未明授權回拒絕，無插件實作依賴。
- Verify: `cargo test --locked --offline -p kamino-agent-component-write-transaction`

### T11a 版本化解碼與整數運算（R2–R5、R14）
- Contract: no
- Contract outputs/inputs: vendor 的 market、reserve、obligation bytes → 受檢私有欄位與定點工具。
- Depends on: T02、T03
- Files: K/src/{layout,fixed}.rs、K/src/tests/vendor_vectors.rs、fixtures/klend/position/layout.json
- Done when: 表列 vendor 欄位偏移、寬度及單位，覆蓋費率、期限、group、cap、oracle、累計因子。錯版、截短、溢位和捨入各有獨立向量，不改舊查詢輸出。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --lib`

### T11b 全倉利息與風險（R2–R5、R14）
- Contract: no
- Contract outputs/inputs: T11a 私有欄位、slot 與鏈上時間 → 全倉刷新數值、前後健康與各項限額。
- Depends on: T11a
- Files: K/src/position_risk.rs、K/tests/position_risk.rs、fixtures/klend/position/risk.json
- Done when: 驗利息、價格、borrow factor、group、有效 max LTV、liquidation、限額、零分母及相等處不同比較規則。測試 target 直接編譯該私有來源，T11 再登記模組。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_risk`

### T11 KLend 完整選倉與 refresh（含 T11a、T11b 證據，R1–R5、R14）
- Contract: no
- Contract outputs/inputs: confirmed 觀察與原始帳戶 → K 私有 VerifiedPosition、共用 refresh 前綴、健康與費率計算原語。
- Depends on: T11b
- Files: K/src/collateral.rs、K/src/collateral/{snapshot,refresh}.rs、K/tests/position_core.rs、K/tests/position_support/mod.rs、fixtures/klend/position/common.json
- Done when: 在 collateral.rs 以 path 登記 T11b 的 position_risk.rs，沿用既有 layout/fixed/選倉、ATA、PDA 和指令工具，按 vendor 補足 market、reserve、borrow 配置與時間，核多 reserve、同筆重複、referrer padding、利息、價格、group、閾值、缺欄、過期與緊急模式。禁止複製四份 refresh。為後續獨立 target 提供僅測試用私有模組入口，可用 Rust path 指向同一來源，不導出 helper。原唯讀向量逐項不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --lib --test position_core --test collateral --test contract`

### T12 Host 模擬流程與效果隔離（R1、R7–R12、R15）
- Contract: no
- Contract outputs/inputs: T03 ports 與 T10 task 答案 → 可注入 planner 的 Host session。執行能力預設缺席，RealTaskRunner 尚不提供。
- Depends on: T04–T10
- Files: H/src/host/{mod,machine,position,position_io}.rs、H/tests/{public_surface,position_flow}.rs
- Done when: 注入唯一端點、clock、nonce、store、兩種 transport 及 planner，先以 scripted planner 跑通讀取、驗費、模擬、保存與一次輸出。只有 task 結果推進，無簽送能力仍可完整模擬。執行入口由 HostTasks 預設拒絕，只有 T18 可接上正式能力。確認 store 故障不給可用 digest，讀路徑不啟用持倉任務。預先凍結 T17 呼叫的單一 Host task 及 T18 實作的 port。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_flow --test public_surface --test boundaries --test wiring`

### T13 存入（R1、R2、R6、R7、R10、R14）
- Contract: no
- Contract outputs/inputs: Deposit(N)、VerifiedPosition → existing 或原子建立的完整計劃。
- Depends on: T05、T11
- Files: K/src/position_deposit.rs、K/tests/position_deposit.rs、fixtures/klend/position/deposit.json、H/tests/position_cases/deposit.rs
- Done when: 從既有 collateral 規劃重用驗證及 builder。既有倉、零倉 metadata 有／無、PDA 已佔、掃描失敗、來源額度、0 產出、取整、建戶大小與租金都有獨立向量。提交 C1 使用的 CLI 案例，檢查完整交易與零 signer。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_deposit --test collateral`，CLI 於 T17 C1 重跑。

### T14 提取（R1、R3、R6、R7、R10、R14）
- Contract: no
- Contract outputs/inputs: Withdraw(N/All)、VerifiedPosition → 固定 cToken 的提取計劃。
- Depends on: T05、T11
- Files: K/src/position_withdraw.rs、K/tests/position_withdraw.rs、fixtures/klend/position/withdraw.json、H/tests/position_cases/withdraw.rs
- Done when: 部分、全取、拒絕超額、缺 ATA、排隊、cap、最大可提界限與關倉警告。特別驗有債時全取不安全即拒絕，無 MAX 或自動縮量。封包與投影一致。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_withdraw --test collateral`，CLI 於 T17 C2 重跑。

### T15 定額償還（R1、R4、R6、R7、R10、R14）
- Contract: no
- Contract outputs/inputs: Repay(N)、指定 reserve 正債 → settle、實扣、penalty、餘債與 RepayV2。
- Depends on: T05、T11
- Files: K/src/position_repay.rs、K/tests/position_repay.rs、fixtures/klend/position/repay.json、H/tests/position_cases/repay.rs
- Done when: 欠 100 還 40/100/101 與小數尾差、累計因子、罰金、最低殘值、無債、代還、錯 mint、餘額不足都核對。解碼每格 meta、discriminator、LE N、完整 refresh，無借款、建倉或額外轉帳。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_repay`，CLI 於 T17 C3 重跑。

### T16 淨額借款（R1、R5、R6、R7、R10、R14）
- Contract: no
- Contract outputs/inputs: Borrow(N)、有抵押的已驗證倉 → 淨入、費用拆分、增債、前後風險與 BorrowV2。
- Depends on: T05、T11
- Files: K/src/position_borrow.rs、K/tests/position_borrow.rs、fixtures/klend/position/borrow.json、H/tests/position_cases/borrow.rs
- Done when: 首借與加借、空位、referrer、ATA 建戶、費用半整／最小／零、非零費向量、gross 流動性、利用率等號、借款上限、期限、禁借、超 LTV、無抵押、錯目的地均有證據。逐格比對指令並驗淨增恰 N。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_borrow`，CLI 於 T17 C4 重跑。

### T17 逐步登記與 CLI 驗收（R1–R11、R14、R15）
- Contract: no
- Contract outputs/inputs: T12 session、T13–T16 的私有 planner 與案例 → 正式 kamino-agent 模擬入口。
- Depends on: T12–T16
- Files: K/src/{lib,position}.rs、K/tests/public_surface.rs、H/src/{main,position_cli}.rs、H/tests/{position_cli,position_modes}.rs
- Done when: 此 PR 只做入口、靜態登記與測試接線。K 僅輸出一個 PositionPlannerTask，私有 registry 用 exhaustive match，未登記回 UnsupportedOperation。C0 接文法及端點，合法執行仍鎖住。C1 登記 deposit，C2 加 withdraw，C3 加 repay，C4 加 borrow，每個 commit 加入該操作的 H/tests/position_cases 案例並重跑前面全部。使用同一 argv→Host 入口和隔離 transport，驗預設及 --simulate-only × TTY/管線 × text/JSON × 無 socket，獨立解完整交易，查 signer、prompt、send、status 計數都 0。二進位另測 --help、無效模式與未授權執行，不能用真 RPC 測成功。C0–C4 各記 SHA、用例數及結果。
- Verify: C0 起 `cargo test --locked --offline -p kamino-agent-host --test position_modes --test write_wiring --test acceptance`，C1 起每步 `cargo test --locked --offline -p kamino-agent-host --test position_cli`、`cargo test --locked --offline -p kamino-agent-plugin-klend --test public_surface`。C4 再跑 `cargo test --locked --offline --workspace --all-targets`。

### T18 共用確認、簽送及追蹤接線（R7、R8、R11–R15）
- Contract: no
- Contract outputs/inputs: T10 要求、T12 執行 port、T17 四命令 → 獨立 signer 與簽送收據，發行政策受 D1 控制。
- Depends on: T17
- Files: H/src/host/tasks.rs、H/src/host/tasks/{authorization,execution}.rs、H/tests/{position_execute,position_replay,position_tracking}.rs、J/src/{lib,client}.rs、J/tests/{public_surface,signer_client}.rs、crates/host/signer/tests/e2e.rs
- Done when: 正式配置預設關閉。只有 D1 B 有明文批准才可用受版本審查的正式接線開啟，禁止 URL、環境、測試編譯旗標或任意 HostConfig 提升權限。未批准版仍跑同一執行機器的完全隔離組裝。兩個分開的程序對同一 temp root 成功重驗及競爭，含原時限相等、逐欄變造、重複 claim。查身份、費租、重模擬、簽前換 hash、簽後過期、錯簽、錯回傳簽章、timeout、duplicate、重送 0–2 次、processed、finalized、鏈錯及 unknown 全有次序與精確 bytes 計數。保留無 key/control 依賴，J 以任務封裝 prepare_sign_request，舊 Host 直接呼叫與 signer e2e 測試同步遷移。v1 的 RealTaskRunner 裸 sign/submit/resend 入口不得給新版執行權，將其固定拒絕，v2 只經受檢 port。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-signer-client`，`cargo test --locked --offline -p kamino-agent-host --test position_execute --test position_replay --test position_tracking --test write_boundaries --test signer_boundary_audit --test position_cli`

### T19 文件、輸出遷移與手動 smoke（R7–R10、R15、R16）
- Contract: no
- Contract outputs/inputs: 實際發行政策、v2 schema 和 CLI → 一致的說明、範例及分階段 smoke 記錄。
- Depends on: T18
- Files: README.md、docs/signing/{README,limits,signer-host}.md、H/tests/mainnet_smoke.rs、H/tests/position_docs.rs
- Done when: 文件清楚說明目前批准狀態、公開 RPC 隱私、socket、四個命令、v1 遷移、TTL、過期與查簽章。保留唯讀 smoke，寫入 smoke 必須 ignored 加環境 opt-in，只接模擬能力且不呼叫 signer/send/status。提前拒絕標未完成模擬，程式 err 標模擬失敗，只有真正通過才報成功。不得把手動 smoke 納入 CI 或發布門檻。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_docs --test mainnet_smoke`，`cargo test --locked --offline -p kamino-agent-host --test mainnet_smoke -- --list`。此處不執行 ignored 測試。

### T20 主任獨立驗收（R1–R16）
- Contract: no
- Contract outputs/inputs: 各 PR SHA、D1–D4 定案與離線指令 → 逐條證據、未證缺口及是否可發布。
- Depends on: T19
- Files: 主任專用 `plans/20261225T1140Z-position-management/acceptance.md` 或等值 Orca 驗收記錄，無程式變更。工程 worker 不寫 plans。
- Done when: 主任在禁外網、無真實 key/keychain、乾淨 HOME/XDG、可用離線 Cargo cache 的隔離環境重跑。逐 R 記版本、命令、fixture、輸入、預期、實際、退出碼、trace、判定與缺口。核對四項皆實際模擬，該拒絕的分支並未簽送，外連／真簽／真送數均為 0。檢查 C0–C4 紀錄，未證不得算通過，不因 smoke 未跑阻擋。D1 A 明寫主網僅模擬。
- Verify: [architecture.md](architecture.md) 第 8 節全部離線命令。另 `git diff --check`，`git status --short --branch`。

---

## 實機回歸修復追加任務（架構設計司修訂，主任核對需求對齊通過；見 amendments）

以下 Files 沿用 §1 縮寫；測試名為各 crate tests/<名>.rs。P(crate) = `cargo test --locked --offline -p <crate>`。新增公開面同步 lib.rs 與 public_surface，不得開測試旁門。T21 先凍結共同契約，T22–T26 可並行（以 scripted 答案獨驗），T27 接線，T28 主任重驗。tx-output/v2 未對外發布，沿用 v2 並更新 schema/負例/遷移文件。

### T21 共同型別與任務（R1、R9、R10、R14、R15）
- Contract: yes
- Contract outputs/inputs: D 的受檢 ScanEvidence、AccountDemand、ObservedBatch、PositionSnapshot、PositionFailure；A 對齊 ReadPositionSnapshotTask/PositionPlannerTask/SimulatePositionTransactionTask 型別化輸入輸出；PositionTaskResult<T>（或 ProcessResult<Result<T,PositionError>>）。
- Files: D/src/position.rs、A/src/contracts.rs、contracts/position/tx-output-v2.schema.json、D/tests/position_data.rs、A/tests/position_contracts.rs。
- Depends on: none
- Done when: 不完整批次不能建構、缺席不能冒充未讀；早拒可在無 wallet/mint 封報、成功不可；錯誤碼可往返；schema 正負例與反序列化更新；分段遷移保持可編譯。
- Verify: P(kamino-agent-data)、P(kamino-agent-component-task-contract)

### T22 RPC 觀察（R1、R9、R14）
- Files: Q/src/{position_read,task}.rs、Q/tests/position_read.rs、fixtures/rpc/position-script.json
- Depends on: T21
- Done when: 保留跨頁異槽拒絕；500→500、500→501、485888222→485888225 成功並保留真實 S/F/B；499、缺 context、低於探索下限、長度不符、截斷、重複、錯 genesis 各有定位；全 null 與無回應可區分；逐包核 endpoint/confirmed/minContextSlot；Q 區分暫時不可用/完整性不足/不支援配置。
- Verify: P(kamino-agent-plugin-rpc)

### T23 選倉與資產閉包（R1–R5、R14）
- Files: K/src/{position,position_deposit,position_withdraw,position_repay,position_borrow,position_risk}.rs、K/src/collateral/{snapshot,refresh}.rs、K/src/layout.rs、K/tests/position_*.rs
- Depends on: T21
- Done when: K 從 B 重推導完整引用（存借 reserves、oracle/TWAP、mint、token programs、vault、本人 ATA、referrer、Clock、PDA/metadata）；明示非成員、唯一變多、零倉轉有、PDA 佔用、倉消失、換 reserve/oracle、漏非目標債務、錯 ATA、過期價格與未支援配置逐一拒絕；地址穩定金額改變用 B 重算；價格以鏈上時間/真實 oracle 驗證不得用本機時間；自動選倉/新建以 T≥B 重掃覆核（≤32 slots、一次重取）；缺失/超界回 SnapshotIncomplete；四操作完整同批正例。
- Verify: P(kamino-agent-plugin-klend)

### T24 模擬證據（R7、R9–R12、R14）
- Files: X/src/{position,rpc}.rs、K/src/{position_core 模擬核驗任務}、X/tests/position_rpc.rs、K/tests/position_core.rs
- Depends on: T21
- Done when: 模擬封包獨立解碼；K 提供必要模擬後帳戶與預期變化（含預期新建/關閉）；X 對支援下限的 blockhash/費用/模擬帶最新下限並驗回應（模擬不早於 B/選擇覆核/blockhash context）；K 驗同次回讀，較新有效、倒退、漏帳、錯差額、建立與關閉各有判定；err=null 但必要證據不足仍拒絕。
- Verify: P(kamino-agent-plugin-tx-submit)、P(kamino-agent-plugin-klend) --test position_core

### T25 單一決策終態（R7、R8、R10–R15）
- Files: C/src/{position_task,position_policy,position_execution}.rs、C/tests/position_machine.rs
- Depends on: T21
- Done when: 已解析請求先進 PositionTask；每效果回具階段/固定碼失敗；逐要求注入失敗（含無 mint 損壞預覽）每路徑唯一終態，無拒絕後效果，政策拒絕零讀鏈；狀態映射 refused/needs_preview/simulation_failed/rejected/failed/unknown 正確；未確定送達永不降為未送；模擬重用 K 核驗答案；移除補欄位強行規劃的測試預期。
- Verify: P(kamino-agent-component-write-transaction) --test position_machine

### T26 投影與交付（R15）
- Files: U/src/position_output.rs、U/tests/{position_cli,write_projection}.rs、H/src/host/mod.rs 的 HostIo、fixtures/transactions/position-output.json、輸出遷移文件
- Depends on: T21
- Done when: 早拒可在無 wallet/mint 時投影完整報告（未知欄位 null + 逐欄唯一 missingReasons）；text/JSON 同源、schema/敏感字串對照；敏感投影拒絕、寫入前失敗、部分寫入、stderr 故障可注入且無第二份文件/洩漏；已封報後投影/寫入失敗保留 report 與送達證據。
- Verify: P(kamino-agent-plugin-terminal)

### T27 正式接線（R1、R7–R15）
- Files: H/src/position_cli.rs、H/src/host/{position,position_io,machine,rpc,tasks}.rs、H/tests/{position_flow,position_endpoint,position_modes,position_cli,position_execute,position_replay,position_tracking}.rs、H/tests/position_support/rpc.rs
- Depends on: T22–T26
- Done when: Host 正常交付只走 Terminal→ProjectReport→WritingOutput→Reported；業務失敗亦恰一份 stdout、stderr 空、exit 1；移除 TaskStopped→Failed 旁路；解析 help/語法先於 store，顯式 wallet 不依賴 binding；移除 FixturePlanner 覆蓋輸入（正式 adapter 只注入 transport/時鐘/store/I/O/隔離 signer）；翻轉以空輸出作成功的舊斷言；四命令×顯式/binding×text/JSON×預設/明示模擬逐案核 stdout/stderr/exit/效果數/資源釋放（含 429、逾時、planner 原碼、費租、投影失敗）；保留 query/binding cli-output/v1 回歸。
- Verify: P(kamino-agent-host) --test position_flow --test position_endpoint --test position_modes --test position_cli --test position_execute --test position_replay --test position_tracking --test boundaries --test public_surface --test write_boundaries --test signer_boundary_audit --test acceptance --test wiring

### T28 真實向量與主任重驗（R1–R16）
- Files: 新增 fixtures/rpc/position-mainnet/ 錄製資料及 manifest、H/tests/{position_cli,mainnet_smoke}.rs、H/tests/position_cases/*、主任另記 acceptance.md
- Depends on: T27
- Done when: 以公開向量（wallet Cv4Yf…、market 7u3He…、obligation FWNcAv…、reserve D6q6…；deposit 1000 及另外三命令合法單位）離線重播錄製真實序列（保留實際 slot、地址順序、公開帳戶 bytes、來源時間、預期，去認證/私密），經正式接線逐案記最後 RPC、決策碼與輸出；另由人員明選 KAMINO_RUN_MAINNET_SMOKE=1 ignored 測試錄製/觀察真實唯讀序列（可選無簽模擬，絕不 execute）；四條成功另以完整可行向量證明有 simulateTransaction、零 signer/send/status；真倉不適用須具名拒絕並標未完成模擬；手動 live 不作發布門檻，離線錄製回歸與局部反例必須通過；主任以隔離禁外網環境跑 fmt/check/workspace all-targets/doc 與 R1–R16 補驗並更新 acceptance.md。
- Verify: 隔離環境 `cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`

## Scope 定價與只模擬增補（T29–T38）

董事長於 2026-12-26 選 A，並要求新增 Scope 預言機 plugin，把解碼封裝為 task machine 對外調用。以下 T29–T38 為追加切片，配合 architecture.md §9–§14。原 T01–T28 與 R1–R16、D1–D4 不變。

路徑 H=crates/host/cli，D=crates/data/shared，A、C=crates/components/{task-contract,write-transaction}，Q、O、K、Sx、X、U=crates/plugins/{rpc,scope,klend,solana-tx,tx-submit,terminal}，F=fixtures/rpc/position-scope-mainnet，G=fixtures/klend/position/scope。Files 為各片可寫邊界，花括號展開，未存在者擬新增。原 fixtures/rpc/position-mainnet/ 四案及 manifest 不改。不改 vendor。

Verify 中 P(name) 表示 cargo test --locked --offline -p name，單一 target 加 --test 名稱。W 表示 cargo check --locked --offline --workspace --all-targets。每個列名 target 必須執行非零案例。隔離外網、臨時 HOME/XDG/TMPDIR、使用預備妥的離線 Cargo cache，CARGO_NET_OFFLINE=true，固定時鐘、無真金鑰，手動 smoke 僅限 T38。所有片先列可使錯誤實作失敗的反例，再列成功證據。不得以實機代替本地契約測試。

### T29 固定公開原件、校正資料及獨立價格向量（R1、R6、R9、R14、R16）
- Contract: no（evidence 切片）
- Contract outputs/inputs: 公開原件、校正後預期價格及 B 證據 → T30/T32/T33/T37 的唯讀向量。
- Depends on: 無。主任已完成 2026-12-26 的一次公開唯讀採集，無須重新採集。
- Files: F/{README.md,manifest.json,independent-exploration-capture.json,scope-types-and-feed-decode.json,expected-corrected.json,cli/*}、H/tests/position_scope_capture.rs
- Done when: 來源由主任提供 memory/2026-12-26-scope-capture/ 原件，先掃敏感資料，測試不得依賴個人主目錄。保存原件、來源雜湊、scope-types 1.0.0 指定 commit、主網 owner 與獨立結果。核最末 GMA 請求和 21 個原始回覆與 batch.accounts 相符。以原 bytes 和獨立算術得 architecture §9.1 四列，含 B Clock 1798233425、spot 180/120 秒、emergency 均 0、完整 u128 債務。精確大整數期望值用十進位字串。禁止引用摘要錯值作 oracle。區分原 T28、獨立 GMA、舊 CLI 重跑及未來新 CLI。未取得真成功不得拼接。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_scope_capture`。更換順序、少一筆、lamports 或一個 byte 改變、誤用摘要與時間、截 u128 都應被識別。核錄製無 signer、私鑰、憑證、送出或查交易狀態。

### T30 共同資料、權限、任務宣告與插件登記（R1、R6–R11、R14–R16）
- Contract: yes
- Contract outputs/inputs: 先凍結 architecture §10.1 的五份型別契約、錯因、B 與 T 證據、每輪用途上限、合法和非法樣例。
- Depends on: 無。以 §9.1 做值域，不依賴插件實作。
- Files: Cargo.toml、Cargo.lock、O/Cargo.toml、O/src/lib.rs（只建 crate 外殼）、H/Cargo.toml、D/src/{lib,position,oracle}.rs、D/tests/{position_data,oracle_data}.rs、A/src/contracts.rs、A/tests/{contracts,position_contracts,public_surface}.rs、H/tests/{boundaries,write_boundaries,public_surface}.rs、contracts/position/tx-output-v2.schema.json；若需調整原描述符，於本片同步 H/src/{position_cli,host/position}.rs 的型別相容轉接，不開新能力。
- Done when: 共用物件有私有欄位和受檢建構，保留 executable、來源地址與批次關聯，區分 NoExternalDecode 和缺答案。拒絕重複、越界、錯 B、無效身份、缺用途與偽造反序列化。A 只有 TaskKind、Input、Output、AUTHORITY，新增任務都是 ReadOnly。workspace 登記 O，H 依 O，O 正式依賴只含 kernel/data。依賴檢查涵蓋全部插件雙向、clock、外網、簽送權及公開面。舊契約過渡須可編譯，不能使裸計劃變成已授權計劃。schema 保留 simulated 且 digest/expiresAt 同時為 null。Cargo.lock 只增本地依賴圖，不新增遠端解析。若須重建 lock，僅此片以離線資料更新後再作 locked 驗證。
- Verify: W；P(kamino-agent-data)；P(kamino-agent-component-task-contract)；P(kamino-agent-host) --test boundaries --test write_boundaries --test public_surface。核 descriptor 實際型別及原共享寫入、preview、簽送權數量不增。

### T31 Q 真正的單批 RPC 能力（R1、R9、R14）
- Contract: no
- Contract outputs/inputs: 沿用 position_read.rs:637–742，提供接受原掃描 S 與探索最高槽的 final batch 呼叫，不進第二次隱式掃描。
- Depends on: T30
- Files: Q/src/{lib,position_read,task}.rs、Q/tests/{position_read,state_machine,public_surface}.rs、Q/tests/fixtures/position_scope_batch/*
- Done when: 請求 minContextSlot=F，回覆 B≥F，原樣保留地址次序、null、executable、owner、lamports 和 bytes。不得靜默截斷、重排、分批補齊或用探索快取。區分不可用、不完整和明確不支援。無 plugin 內重試、sleep 或換端點。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-rpc --test position_read --test state_machine --test public_surface`。用合成 transport 可獨立驗，T37 再接原件。涵蓋 S<F=B、S<F<B、callerFloor 最大、B<F、截短、全 null、重複、頁面跨槽、限量、不可用、429、缺 context、資料上限和單批超限。逐包核一次 final GMA 和 confirmed。

### T32 O 新 Scope plugin 及解碼 task machine（R6、R14、R16）
- Contract: no
- Contract outputs/inputs: 只公開解碼任務和必要的宣告入口，按 architecture §11 實作 Accepted、CheckingFeed、DecodingEntry、Sealing 與七個互斥終態。
- Depends on: T29、T30
- Files: O/src/{lib,task,layout,decode}.rs、O/tests/{decode,state_machine,public_surface}.rs、O/tests/fixtures/*。T30 預留必要離線測試依賴，O 不依賴其他 plugin。
- Done when: 私有函數處理 28712 bytes、header、40+56×i、十進位數及鏈上時間，無 RPC、Clock 讀取、KLend 規則或簽送。共用表一次處理四個位置，位置由陣列下標決定。全成功才有受檢事實及 SimulationOnly，任一失敗無部分輸出。每次循環消耗一項，終態不可再推進。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-scope`。核真實 13/456/175/462 原值與尾欄全 0，額外測 0/511/512、錯 owner、錯 feed、可執行、截短、未知版、錯 discriminator、零值、無效時間、更新槽超 B、首尾項失敗、重複需求及跨批替換。窮舉表內轉移、非法事件、所有終態與實際 run 回覆。不可由受測程式產自己的期望值。

### T33 K 依賴閉包、Clock、解碼需求及價格消費（R1、R6、R9、R14）
- Contract: no
- Contract outputs/inputs: 以原 K 來源新增明確批次 port；探索只產生需求，B 重建所有存借、目標及角色，核 Clock 與可選缺席，保存 T，漂移或超界最多整輪重取一次。
- Depends on: T29、T30。注入腳本批次和共用型別的事實替身，無須等待 T31 或 T32。
- Files: K/src/{lib,rpc,layout,position,position_risk,position_oracle}.rs、K/src/collateral/snapshot.rs、K/tests/{position_batch,position_risk,position_oracle,public_surface}.rs、G/oracle/*
- Done when: 拆開帳戶驗證與觀測消費，不能在需求產生前要求 O 答案。K 私有保存 reserve/用途對照，僅支援單段配置。對回傳事實核原輸入、完整位置集、身份、來源限制，按各 reserve 做精確換算與時間、偏差、heuristic、禁用檢查。整倉收窄用途。相容入口無法繞過，原 Pyth 照舊。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_risk --test position_oracle --test public_surface`。實證 B 可獨立掛入價格檢查。測新建、明選、自選、T=B/T>B、32/33 slots、錯選、跨輪舊值、錯 Clock、未來價、上限及多一秒、偏離恰等門檻、指數 36/37、縮放歸零、全零鏈、未支援多段、兩 reserve 共表、只錯非目標、目標不在原倉及錯配 TWAP。

### T34 C 只模擬狀態與 U 報告（R7、R8、R10–R15）
- Contract: no
- Contract outputs/inputs: PositionTask 以單一入口接受計劃及限制；受限成功走獨立轉移，simulated 帶收據、submitted=false、signature/digest/expiresAt=null，無 StorePreview 或預覽到期提示。
- Depends on: T30。注入受檢規劃答案。
- Files: C/src/{lib,position_task,position_policy}.rs、C/tests/{position_machine,public_surface}.rs、U/src/position_output.rs、U/tests/{position_cli,write_projection}.rs、fixtures/positions/scope-output/*
- Done when: 已存在有效確認但重規劃受限時，ExecutionDisabled 早於重模擬、CheckSignerIdentity、ClaimPreview、Sign、Submit、Status。原預覽無效照既有兩條出口。C 掌握效果，U 只投影。中間相容轉接僅限舊的非 Scope 流程，T35 移除正式裸計劃入口。
- Verify: `cargo test --locked --offline -p kamino-agent-component-write-transaction --test position_machine --test public_surface`，`cargo test --locked --offline -p kamino-agent-plugin-terminal --test position_cli --test write_projection`。以「模式 × 限制 × 原確認狀態 × 觀測結果 × 模擬結果」列可達組合及禁用效果，含有效舊 digest、逾期、缺失、標記遭移除、不受限對照、早拒、模擬失敗、交付失敗與無重複報告。

### T35 H 正式接線與模擬上下文（R1、R7–R15）
- Contract: no
- Contract outputs/inputs: 正式 adapter 經單端點 Q→K 需求→按型別呼叫 O→K 規劃→C 決策。
- Depends on: T31、T32、T33、T34。可先按替身開工，正式開放及合併另依賴 T36 通過（先合 T36，再合 T35）。
- Files: H/src/{position_cli,host/position,host/position_io,host/rpc,host/tasks}.rs、H/tests/{position_harness,position_flow,position_modes,position_endpoint,position_execute,position_scope_wiring,write_wiring}.rs、C/src/position_task.rs（僅移除過渡入口）、H/tests/position_support/*、X/src/position.rs、X/tests/position_rpc.rs。若 T28 舊終點斷言因正式路徑切換需同步遷移，H/tests/{position_cli,position_cases/mainnet}.rs 只改歷史序列驗證，新增整體案例屬 T37。
- Done when: 逐項核 descriptor，Host 不讀私有欄位或重做政策。傳遞真實 B、T 和 blockhashContextSlot 到編譯、X 模擬和 K 收據驗證。移除逐筆快取冒充 B、旁表 lamports、預讀 block time 與正式裸計劃入口。重取清掉上一輪全部資料；使用真實頁數、缺席和順序。子任務錯誤交唯一 PositionTask，不留假成功或降級入口。
- Verify: W；`cargo test --locked --offline -p kamino-agent-host --test position_scope_wiring --test position_flow --test position_modes --test position_endpoint --test position_execute --test write_wiring`；`cargo test --locked --offline -p kamino-agent-plugin-tx-submit --test position_rpc`。用 spy 證明探索資料和 B 不同仍以 B 為準，共表一次解碼，無 Scope 時無解碼；T>B 且 blockhash 較新或較舊的請求與驗收下限一致。錯 descriptor、中途失敗及舊確認皆無未授權效果。

### T36 K 全倉刷新、四操作與交易證據（R1–R6、R10、R14）
- Contract: no
- Contract outputs/inputs: 全部舊存借及新目標各自先通過價格檢查，鏈上和本地刷新角色一致。
- Depends on: T33。使用受檢事實替身，獨立於 H。
- Files: K/src/{position,position_core,position_deposit,position_withdraw,position_repay,position_borrow}.rs、K/src/collateral/refresh.rs、K/tests/{position_core,position_deposit,position_withdraw,position_repay,position_borrow}.rs、K/tests/position_support/*、G/actions/*、Sx/tests/position_codec.rs
- Done when: 四操作消費同一輪刷新值，不能僅調過 refresh 隨後使用舊值。保留每 reserve 一次 RefreshReserve、唯讀 feed 第六個 meta、正確佔位與順序、一次 RefreshObligation、唯一 V2 主指令。無新增 Farm、額外取價指令或拆單。含 Scope 時不因非目標或新建漏掉限制。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_core --test position_deposit --test position_withdraw --test position_repay --test position_borrow`，`cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`。驗 R2 存入 floor/ceil、零倉及來源額；R3 部分、全提及健康；R4 定額、無債、超還及尾差；R5 首借及追加、淨額、含費債務和 LTV。涵蓋超過 2^53、u64 邊界、stale、兩種 Farm、緊急、缺價、交易過大與原 Pyth 對照。獨立解碼 message 及 accounts。

### T37 四操作正式離線重播、說明及手動驗收入口（R1–R16）
- Contract: no
- Contract outputs/inputs: 以 T29 原始最終 GMA 逐包測 Q、O、K；若獨立採集的探索順序有別，分層重播並註明邊界，不把它接在舊 CLI 後。原 T28 保留檔案完整性與歷史前綴回歸。
- Depends on: T29、T35、T36
- Files: H/tests/{position_cli,position_replay,position_docs,mainnet_smoke,position_scope_cli}.rs、H/tests/position_cases/{mainnet,scope}.rs、G/cli/*、F/replay/*、README.md、docs/position-scope.md。原件和 T29 預期值不得修改。
- Done when: 另有四份合法完整合成 RPC 劇本，走正式 Host、真插件、隔離 transport，覆蓋預設和 --simulate-only，明列 synthetic。Scope-only 及非目標 Scope 的執行反例須從正式入口拒絕。文件列出版本限制及無可用確認的輸出。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_scope_cli --test position_cli --test position_replay --test position_docs --test position_execute --test legacy_write_lock --test boundaries`。每次成功模擬恰 1 次、exit 0，實際模擬失敗 1 次、exit 1，早拒 0 次、exit 1，語法錯誤 exit 2。Scope 全部 signer 連線、簽名、send、status、可執行 preview 寫入均 0。核完整 v0 零簽名佔位、confirmed、sigVerify=false、replaceRecentBlockhash=false、fee/rent、B/T 下限、err、後帳戶與唯一 v2 報告。無法取得交易真值時明列缺失，敏感資料不得進輸出。

### T38 主任獨立驗收及逐項判定（R1–R16）
- Contract: no
- Contract outputs/inputs: 主任獨立驗收紀錄及去敏觀察附件。
- Depends on: T37
- Files: 主任專用 plans/20261225T1140Z-position-management/{acceptance,amendments,README}.md、plans/README.md；另留去敏觀察附件。若實機取得完整新向量，由主任另存 F/post-integration/ 含原始交換、manifest 與預期結果，沿 T37 測試重播。此片不改實作或舊向量。
- Done when: 每案記基線、資料來源、B/T、耗時、批次大小、RPC 及效果計數、狀態、退出碼、限制與未證。真價格、合法無簽流程、原真倉四結果分三欄，不能以 ignored 測試通過代證成功。
- Verify: 隔離下 `cargo fmt --all -- --check`、W、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`。檢查舊原件未變、無真金鑰、無外連、無新主網 execute 行為。非 Scope 確認、提交及不確定結果全用替身。
- 主任手動觀察: 既有一次採集足作 T29。新版本若按原 R16 另做實機觀察，只由主任顯式 KAMINO_RUN_MAINNET_SMOKE=1，單獨選 H/tests/mainnet_smoke.rs 的 ignored mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing。隔離空 HOME/XDG/TMPDIR，不配 signer，原錢包、market、obligation、D6q6… 明選，公開端點，四命令各 1000，withdraw 用 collateral-base-units，其餘 liquidity-base-units。預設或 --simulate-only，每條命令單獨記錄，不用真鑰、不 execute、不送出、不查狀態。不得把 37Jk… 還款替代原 USDC 例。若未跑或真倉限制阻斷，逐條標「實機成功未證」。若已具備合法條件仍因本案錯誤無法通過，退回對應切片。

### T39 修正真實 SPL Mint 帳戶驗證（R1–R6、R14）
- Contract: no
- Contract outputs/inputs: 沿用 K 既有 mint 驗證契約；只修正對真實標準 SPL Mint 82-byte layout 的判讀，不改其他角色或行為。
- Depends on: T33、T36
- Files: crates/plugins/klend/src/collateral/snapshot.rs、crates/plugins/klend/tests/position_support/mod.rs、crates/plugins/klend/tests/{position_batch,position_deposit,position_withdraw,position_repay,position_borrow,position_core}.rs、crates/host/cli/tests/position_support/rpc.rs（只改測試 support 的假 mint fixture 為真實 SPL Mint layout，不改 host 測試邏輯）
- Done when: T37 發現 production 缺陷——既有 validate_mint_account 把 SPL Mint bytes[0..32] 當 mint address，但真實 SPL Mint base layout 為 82 bytes：0..4 COption mint_authority tag、4..36 mint_authority、36..44 supply、44 decimals、45 is_initialized、46..50 COption freeze_authority tag、50..82 freeze_authority；mint 身分由帳戶地址本身核對，不從 bytes 取 mint address。改為只接受 owner==token program、len==82（Token-2022／extension 維持拒絕）、COption tags 合法（0 或 1）、decimals 符合 reserve、is_initialized==1；其餘不變。所有測試 mint fixture 改為真實 SPL Mint layout；加正例（T29 真實 USDC/cbBTC mint bytes 可通過結構驗證）與反例（錯 owner、len、decimals、未初始化、非法 COption tag、舊假 layout 拒絕）。原 Pyth／Scope／四操作業務行為不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_deposit --test position_withdraw --test position_repay --test position_borrow --test position_core`，`cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`，`cargo fmt --all -- --check`，`cargo check --locked --offline --workspace --all-targets`，`cargo test --locked --offline --workspace --all-targets` 全綠。T37 於本片合併後 rebase，四份合成 RPC 劇本改用真實 SPL Mint layout（不得再正規化成假 layout），文件同步刪除該項人為正規化說明。

### T40 公開證據：stale/Farm 補採固化與獨立向量（R1、R14、R16、R17、R18）
- Contract: no
- Depends on: 主任已補採（/Users/tszkinlai/.orca/bots/bot/memory/2026-12-26-scope-capture/farm-batch-capture.json，24 筆；摘要 farm-batch-summary.json），按授權固化。
- Files: fixtures/rpc/position-farm-mainnet/{README.md,manifest.json,raw/*,expected-corrected.json}、crates/host/cli/tests/position_farm_capture.rs。原 T29/T37/T38 fixtures 不改。
- Done when: 同一批含 Clock、完整依賴、Farms program、USDC FarmState/UserState、cbBTC FarmState、payer、原 24 帳戶，逐筆保留 null／bytes、順序、owner、executable、slot、時間、SHA-256；獨立核 PDA/bump（USDC UserState 4jbT… bump 254、market authority 9Drv… bump 248）、Farm/User layout、授權、利息及四筆判定；校正 full u128 debt 1511607529512508577549771（低 64 位 7533136453079928267 不得作本金），驗 0/1663 跨越槽價差、USDC 同槽 status=0／cbBTC 跨槽 status=63、三個 stale 位元 111；換錯 seed、錯 layout、截 u128、hash 改動必被識別。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_farm_capture`

### T41 私有共約：Farm/stale 需求、待刷新值與失敗表（R1、R8、R14、R17、R18）
- Contract: no
- Depends on: 董事長批准 T40–T48 範圍（已批准）
- Files: crates/plugins/klend/src/position_farm.rs、crates/plugins/klend/src/lib.rs（私有註冊）、crates/plugins/klend/tests/position_farm.rs
- Done when: 定義由 action、完整倉、目標配置、來源導出的需求、目標及非目標各自的 stale 待刷新值、強制本輪有效價、受檢配對、用途上限及失敗表；無新公開構造器、無公用 Farm DTO/旗標/指令種類/新 TaskKind/schema；四動作 × 目標兩側四種配置 × 非目標四種配置共 64 組純規則覆蓋；來源及舊 API 不被放寬。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_farm --test public_surface`

### T42 B 與帳戶：stale/Farm 角色驗證與 executable 集合（R1、R9、R14、R17、R18）
- Contract: no
- Depends on: T41（真向量於 T40 補驗）
- Files: crates/plugins/klend/src/collateral/snapshot.rs、crates/plugins/klend/src/layout.rs、crates/plugins/klend/src/position_farm.rs（只加私有 layout 子模組宣告／T42 必要私有連線）、crates/plugins/klend/src/position_farm/layout.rs、crates/plugins/klend/tests/position_batch.rs
- Done when: 探索與 B 契約一致，側別不要求對側帳戶；核角色、精確 executable 集合（Token Program 與固定 Farms program executable；FarmState/UserState/feed/Clock 等資料戶不可執行；修正 snapshot.rs:1122）；核完整 PDA/bump、Farm/User owner、長度 8336/920、discriminator、delegate/authority、delegated、delegatee=obligation、owner=wallet、stake u128、同批資料；缺戶與未讀分開；stale 位元僅按 action/來源准入，其餘保持原拒絕。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_batch --test position_farm`

### T43 利息與健康：以明確新價刷新、修正 repay 操作前風險（R2–R5、R14、R15、R17）
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_risk.rs、crates/plugins/klend/src/collateral/refresh.rs、crates/plugins/klend/src/position_repay.rs（風險輸入）、crates/plugins/klend/tests/position_risk.rs
- Done when: 目標及非目標 stale Scope reserve 各自先取得明確有效價、刷新以明確新價計息、驗後置條件才刷新 obligation；禁止同槽 None 配舊滿旗標；驗 LastUpdate.slot=B、timestamp=Clock、stale 清除、ALL_CHECKS、因子合法；零時間增量不跳驗價；K/position_repay.rs:632 操作前風險改用 refresh 後的 health_after（非 B 原緩存 health_before）；B 舊彙總刻意相反亦不改當輪決策；其餘價格/風險拒絕不變。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_risk --test position_repay`

### T44 指令：V2 Farm meta 自動同步與四操作交易證據（R2–R6、R10、R14、R17、R18）
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_deposit.rs、crates/plugins/klend/src/position_withdraw.rs、crates/plugins/klend/src/position_borrow.rs、crates/plugins/klend/src/position_farm.rs（只加私有 metas 子模組宣告）、crates/plugins/klend/src/position_farm/metas.rs、crates/plugins/klend/tests/{position_deposit,position_withdraw,position_repay,position_borrow}.rs、crates/plugins/solana-tx/tests/position_codec.rs
- Done when: 同槽失效及非目標失效皆不可省 RefreshReserve；V2 主操作按側別加正確 UserState/FarmState/Farms program 兩格或佔位（deposit/withdraw Collateral 索引 14/15/16；repay/borrow Debt 索引 9/10/12 或 12/13/14，配置空時兩 readonly KLend ID 佔位＋Farms program），保留末尾 deposit reserves；無 V1 額外 Farm refresh、無單邊/對調/額外戶/錯旗標；借還目標 debt farm 空時不受 collateral 配置影響；核完整前綴與 V2、交易 1232/1233 bytes、獨立解碼地址/讀寫/簽名/實扣/順序。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_deposit --test position_withdraw --test position_repay --test position_borrow`；`cargo test --locked --offline -p kamino-agent-plugin-solana-tx --test position_codec`

### T45 收據：FarmState/UserState post 回讀與持倉證據（R3、R7、R10、R14、R17、R18）
- Contract: no
- Depends on: T41
- Files: crates/plugins/klend/src/position_core.rs、crates/plugins/klend/tests/position_core.rs（如採加強版 post executable 驗證才另加 crates/plugins/tx-submit/src/rpc.rs、crates/plugins/tx-submit/tests/position_rpc.rs）
- Done when: B 與計劃導出完整清單，同一次 post 核 FarmState/UserState 列 Existing、owner/身分/authority/存活/非零 lamports/固定欄、User 最終 stake 與實際 post obligation 相符及與報價交叉核；Farm 總量兩欄一致、按 B 舊 user 與 post user 有符號差額核總量增減；stake 不變容許 CPI 略過；獎勵可更新不整頁比對；關倉先確認條件及關閉再驗 user 歸零；非目標 fresh 與 V2 再標 stale 分辨；原 T24 全部證據保留；偽成功、缺戶、總量錯一、其他人改 vault 拒絕。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_core`（若採加強版另 `cargo test --locked --offline -p kamino-agent-plugin-tx-submit --test position_rpc`）

### T46 正式接通：受檢入口收窄與只模擬（R1–R15、R17、R18）
- Contract: no
- Depends on: T42、T43、T44、T45
- Files: crates/plugins/klend/src/position.rs、crates/plugins/klend/src/position_oracle.rs、crates/plugins/klend/src/{lib,position_deposit,position_withdraw,position_repay,position_borrow}.rs（讀取/規劃入口必要接線）、crates/host/cli/tests/position_scope_wiring.rs、crates/components/write-transaction/tests/position_machine.rs
- Done when: 雙 reserve stale 加舊倉／已質押組合只進受檢入口；由來源上限與擴充能力取最嚴格 usage，無法降級或提升用途；NoExternalDecode 不繞過擴充能力；舊裸 plan 入口拒絕受限輸入；舊有效確認讀出受限計劃回 ExecutionDisabled 早於任何效果；非 Scope 舊流程與 R11–R13 不變；四操作正式接線證明成功模擬、早拒、逾時/失敗後 signer/簽名/send/status/preview 寫入為 0；不可有半套功能上線（未完成前維持原拒絕）。
- Verify: `cargo test --locked --offline -p kamino-agent-plugin-klend --test position_oracle`；`cargo test --locked --offline -p kamino-agent-component-write-transaction --test position_machine --test public_surface`；`cargo test --locked --offline -p kamino-agent-host --test position_scope_wiring --test position_modes --test position_execute --test boundaries`

### T47 離線驗收準備：真補採、合成四操作、重播與手動 smoke（R1–R19）
- Contract: no
- Depends on: T40、T46
- Files: fixtures/rpc/position-farm-mainnet/replay/*、fixtures/klend/position/scope/farm-cli/*、crates/host/cli/tests/{position_scope_cli,position_replay,position_docs,mainnet_smoke}.rs、README.md、docs/position-scope.md（或新增 docs/position-stale-farm.md）
- Done when: 原有 T28/T29/T37/T38 歷史原件保留；補採真 bytes 與合成模擬回覆分區標記，真實與合成互不冒充；另驗四筆可行案例（原提取 1000、原目標另存 100 等；合成 legal 四操作），預設與 --simulate-only 各成功模擬恰 1 次、exit0、simulated、submitted=false、digest/expiresAt/signature/nextAction null、warnings SimulationOnly、無 preview、signer/send/status 0；早拒 0 次 simulate exit1、模擬失敗 1 次 exit1、語法錯誤 exit2；Scope/stale/Farm 受限計劃舊有效確認 --execute 正式入口 ExecutionDisabled 零效果；ignored mainnet_smoke 入口可明選 operation/amount、保存真結果與計數，必須明確檢查 simulated/exit0/無 signer/send/status，不以 cargo exit0 代替；文件列明 stale/Farm 支援範圍、無 Init、debt farm 拒絕、只模擬、主網成功未證。
- Verify: `cargo test --locked --offline -p kamino-agent-host --test position_replay --test position_scope_cli --test position_docs --test legacy_write_lock`；另 `cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets` 全綠。

### T48 主任獨立驗收及主網里程碑（R16–R19）
- Contract: no
- Depends on: T47、董事長定案（已批准）
- Files: 主任專用 plans/20261225T1140Z-position-management/{acceptance,amendments,README}.md、plans/README.md、主任去敏證據附件（memory 不入 repo）。不改 production 或舊向量。
- Done when: 隔離禁外網重跑 fmt/check/workspace all-targets/doc 全綠；逐條記三個 stale 位元、四筆 Scope 事實、Farm 差額、輸入、版本、最後 RPC、實際狀態及限制；主網由主任手動 KAMINO_RUN_MAINNET_SMOKE=1 只讀無簽模擬（公開 mainnet-beta、隔離空 HOME/XDG/TMPDIR、無 signer/金鑰、原四地址、先用極小額：原 withdraw-collateral 1000 collateral 與另存 deposit-collateral 100 liquidity；不 execute/send/status），需至少一筆同錢包/市場/倉/USDC 目標存提經配置抵押 Farm 無簽模擬成功（err=null Passed、完整回讀、report simulated exit0、零 signer/簽名/send/status/preview、無確認憑證、確認提存差額）才設 R19 達標並可 unlock item 310 知識庫；若實機當輪 stale 自然為 0 如實記錄、歷史 stale 用離線證明；其餘原四案按實機逐案判定；門檻未過維持知識庫暫緩，不得以借還/刷新/早拒/離線成功/唯讀採集代替。
- Verify: 隔離下 `cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`；主任主網手動觀察只選 ignored `mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing`（明設 operation/amount 與空環境，不設真金鑰）。輸出逐案保存於主任 memory 並於 acceptance §9 記明。
