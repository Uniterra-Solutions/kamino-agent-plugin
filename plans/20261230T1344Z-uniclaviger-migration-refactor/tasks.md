---
plan_id: 20261230T1344Z-uniclaviger-migration-refactor
title: uniclaviger 全面搬遷重構｜任務切分（前置工作／實作工作兩組）
stage: tasks-ready
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
tasks_owner: 軟件開發司司長
created_at: 2026-12-30T14:00:00Z
updated_at: 2026-12-30T14:00:00Z
---

# uniclaviger 全面搬遷重構｜任務切分（前置工作／實作工作）

由軟件開發司司長切分，主任核對後寫入。基準 main `274b8a5`（已含本計劃包）；需求 `requirements.md`（R1–R11）與架構 `architecture.md` 已定案；本檔只是切分，`plans/` 對實作者唯讀。

## 共用規則（每項 T 都適用）

- 路徑記法同 `architecture.md`：`K=crates/kernel/form`、`D=crates/data/shared`、`C/x=crates/components/x`、`P/x=crates/plugins/x`、`H=crates/host/cli`、`S=crates/host/signer`；源檔相對各自 `src/`，`h/` 表示 `H/src/host/`，測試相對所指 crate 的 `tests/`，表內省略 `.rs`，花括號逐一展開；`crates/host/cli` 的 package 為 `uniclaviger-host`，`crates/host/signer` 為 `uniclaviger-host-signer`。
- 每項 T 一位 worker、一個獨立 PR；`Files` 是唯一可寫範圍，不存在檔案視為新增。不同 T 檔案不重疊；實作切片依 `architecture.md` §8 順序推進（每片通過才開下一片），禁止在未完成前片時先行改動後片檔案。
- **每項 Verify 一律從 repo 根目錄執行**，全部用 `--locked --offline`（P06 的 Python 驗證器除外，標準庫離線）。Verify 只包含已存在或本 T 新建／明確指定的測試二進位名稱，不編造未存在測試；整合閘門固定為：`cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`。
- **oracle 唯讀**：`plans/**`、`fixtures/**`、`contracts/positions/*.json`、`contracts/position/tx-output-v2.schema.json`、`contracts/bridge/bridge-output-v1.schema.json`、`scripts/validate_*`、`vendor/**` 不得修改；fixtures 之後不得被實作 T 改寫，既有期望值、次數、次序、失敗種類、零效果斷言逐條保留。
- **不接受真實交易或使用者操作**：所有驗收為離線自動測試、fixture／模擬、fake clock、scripted doubles 與可重現命令；`mainnet_smoke` 的 4 個 `#[ignore]` 保持 ignored，不作為驗收要求。
- **不新增** crate、持久 schema／欄位、wire 版本、命令、旗標、政策、外部服務或依賴；最後 workspace 由 24 減至 23（撤銷 `crates/components/task-contract`）。
- **R10 同步**：每片除程式碼外必須同步受影響的 root `AGENTS.md`、crate `AGENTS.md`、`docs/{architecture,knowledge-base-index,development}.md` 與相關 `docs/*.md`／`docs/signing/*`、README、十二份 skills、install／skill scripts、plugin manifests（`.claude-plugin`、`.codebuddy-plugin`、`.muse-plugin`、`plugin.json`、`package.json`、`.agents/plugins/marketplace.json`）。路徑驗證用 `uv run --no-project --with tree-sitter --with tree-sitter-rust python /Users/tszkinlai/.pi/agent/git/github.com/Uniterra-Solutions/engineering-judgement-toolkit/skills/manage-repo-knowledge-base/scripts/branch_map_rust.py <unit> --diff <unit>/AGENTS.md`；圖表渲染用 mermaid-cli，未驗者明示。不對外新增或縮減 skill 集合。
- **每片共同門檻**（實作 T 的 Done when 末尾已逐項附上）：先找正式入口、相鄰消費者、原測試與原外部效果；owner、caller、測試、文件與 maps 一起移；舊判斷／`pub use` 舊名／delegate／預設 fallback／別名／雙寫／失責 module 與 Cargo 邊同片清退；不先蓋空殼、不留第二入口；未搬的獨立責任留原位；屬於該操作的 shared 欄位與 task-contract descriptor 同片撤走；每片只准改測試 import、路徑、fixture 接線或操作驅動；owner 的 `machine!` 逐格關閉 `open` 並保留原非法事件結果；結構斷言同片改為同等嚴格。
- **整合順序**：先合併全部前置工作 P01–P06，再依 I02a → I33 的切片順序逐片合併；每片獨立通過自身 Verify 後才開下一片；I33 為主任獨立重跑的最終整合閘門。

## Group: 前置工作（共用契約先行項；Contract: yes）
P01–P06 六項互不依賴、檔案範圍互不重疊，可同時開工；**前置工作最大並行度 6**。每份契約檔只由一個前置 T 修改：P01 獨占 `K/src/lib.rs`／`K/tests/form.rs`；P02 獨占 `D/src/{shapes,contracts}.rs`；P03 獨占 `D/src/{position,write,oracle,positions}.rs`；P04 獨占 `D/src/bridge.rs`；P05 獨占 `D/src/signer.rs`；P06 為唯讀驗證，不修改任何檔案或 contracts/fixtures/schema。
### P01 表單層顯式拒絕、同目標列舉與關閉 open 的內核契約（切片 01）（R6, R7, R8, R10, R11）
- Group: 前置工作
- Contract: yes
- Contract outputs: K/form 的 machine! 表達契約：每個非終態多個事件可指向同一目標並被檢查器認可；缺格不再只能以 open 吞掉，owner 可宣告顯式拒絕／忽略格並由驗證器檢查；validate_machine 產生可判別錯誤（漏格、不可達、重複格、同格重定、未定型拒絕），不誤判合法匯合；既有 machine!/data! 宣告與 doctest 語意不變。
- Contract inputs: 既有 K/src/lib.rs 的 machine!、data!、validate_machine*；K/tests/form.rs 與 doctest；不引入任何業務詞、具體狀態或政策。
- Depends on: none
- Files: K/src/lib.rs；K/tests/form.rs；K/AGENTS.md；root AGENTS.md；docs/architecture.md；docs/development.md；K 的 maps 與圖表
- R#: R6, R7, R8, R10, R11
- Done when: compile_fail 與正向測試覆蓋：缺格、不可達、重複格、同格重定、未定型拒絕、同目標多事件合法；validate_machine 錯誤碼與訊號不變；無業務名詞；既有 K 表單測試全綠；後續切片關閉 open 時可保留原非法事件結果（拒絕或忽略），不造自循環吞錯。
- Verify: `cargo test --locked --offline -p uniclaviger-kernel --test form && cargo test --locked --offline --doc -p uniclaviger-kernel`
### P02 共用中立事實與錯誤／結果形狀契約（D shapes/contracts）（R1, R2, R3, R4, R5, R6, R9）
- Group: 前置工作
- Contract: yes
- Contract outputs: data 層唯一中立事實與跨界錯誤／結果契約：ScopeId、Address、Revision、請求識別、讀取目標、頁游標、區塊位置、帳戶內容或缺席證據、資產與單位、觀察值及來源、交易參數／付款人／收款帳戶／限額／費用樣本／模擬前後值／訊息摘要與簽名／交易識別、轉移識別／來源事件與證明／已觀察入帳資料、版本／指標／歷史摘要／發生時間；checked constructor 與反序列化同一檢查；SafeError、ProcessResult、錯誤碼形狀保持凍結，不新增磁碟 schema。狀態、生命週期、派生判斷、報告結論不進 data。
- Contract inputs: 既有 D/src/{shapes.rs,contracts.rs}、kernel data!；既有 tests/data.rs 斷言；不改既有 DTO 欄位語意，供後續切片引用。
- Depends on: none
- Files: D/src/shapes.rs；D/src/contracts.rs；D/tests/data.rs
- R#: R1, R2, R3, R4, R5, R6, R9
- Done when: 新中立事實型別有 checked constructor、serde round-trip 與 compile_fail（不得附帶 judgement 方法）；負值、錯單位、缺欄、空白識別與偽造缺席證據均拒絕；不把 BindingState、Completeness、PreviewState、BridgeStepState、SignerState 等狀態改名為事實搬入 data；既有 data 測試期望值不變；無新 crate、無新磁碟格式。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test data`
### P03 倉位、寫入與 Scope 資料契約（D position/write/oracle/positions）（R1, R2, R3, R6, R9）
- Group: 前置工作
- Contract: yes
- Contract outputs: 凍結 position/write/oracle 純資料契約：意圖輸入值、費限、實測費租、公開簽名、訊息摘要、發行與到期時間、簽署或提交時間、模擬證據與前後量、預覽／執行授權綁定內容、錯誤與結果形狀、Scope 價格樣本與來源證據、五份 catalog 的 DTO 形狀與版本常數；五份 catalog JSON 保持原樣唯讀。無狀態、無 lifecycle、無 derived judgement、無行為方法。
- Contract inputs: D/src/{position.rs,write.rs,oracle.rs,positions.rs} 與 tests/{position_data,write_data,oracle_data}.rs；contracts/positions/*.json（唯讀契約輸入，不得修改）。
- Depends on: none
- Files: D/src/position.rs；D/src/write.rs；D/src/oracle.rs；D/src/positions.rs；D/tests/position_data.rs；D/tests/write_data.rs；D/tests/oracle_data.rs
- R#: R1, R2, R3, R6, R9
- Done when: 所有跨邊界值 checked 建構與反序列化同檢查；零、負數、超範圍、錯單位、偽造價格／證據拒絕；serde round-trip 與 compile_fail 不洩露判斷方法；catalog 五檔與版本字串原樣；不回歸寫入舊向量（write_data/position_data/oracle_data 期望值不改）；不新增持久欄位。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test position_data --test write_data --test oracle_data`
### P04 跨鏈橋資料契約（D bridge）（R1, R4, R6, R9）
- Group: 前置工作
- Contract: yes
- Contract outputs: 凍結 bridge 純資料契約：四條雙向 native USDC 路線、chain domain、checked 金額與 fee bound、Standard/Fast 模式、CCTP burn message 與 Iris attestation 形狀、步模擬 receipt、transfer record／current pointer／歷史摘要、preview record、報告（stepResult 與 transferStatus 分列、submitted 三態、null 原因、精確十進位字串）、錯誤與具名失敗、chain-neutral FrozenSignedBytes、必要 TTL 與版本常數。狀態與下一步 enum 只是既有凍結值形狀，禁止 judgement／lifecycle 方法。
- Contract inputs: D/src/bridge.rs、D/tests/bridge_data.rs、P02 中立事實、contracts/bridge/bridge-output-v1.schema.json、fixtures/bridge/**（唯讀）。
- Depends on: none
- Files: D/src/bridge.rs；D/tests/bridge_data.rs
- R#: R1, R4, R6, R9
- Done when: 零／負／超精度／>10,000,000／錯鏈／錯 mint 或 owner／缺欄位在構造與反序列化均拒絕；未知必帶原因；既有 bridge_data 向量期望值不變；無 plugin、I/O、clock、ABI、重燒或等待判斷；不新增磁碟欄位或 schema 版本。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test bridge_data`
### P05 Signer 協議資料契約（D signer）（R1, R5, R6, R9）
- Group: 前置工作
- Contract: yes
- Contract outputs: 凍結 CLI-facing signer 純資料契約：v1 單 Solana 槽與 v2 solana_ed25519／evm_ecdsa 獨立槽、scheme／chain／slot／expected identity／capability、公開身分、簽名與 event-account 配置／簽用／撤銷請求回應形狀；v1 向量與預設單鍵＝單 Solana 槽語意保留；不包含 control 封包、私鑰、passphrase、金鑰路徑或解密內容。
- Contract inputs: D/src/signer.rs、D/tests/signer_protocol_data.rs、fixtures/transactions/signer-{protocol,event-capability}-v2.json、fixtures/transactions/vectors.json（唯讀）。
- Depends on: none
- Files: D/src/signer.rs；D/tests/signer_protocol_data.rs
- R#: R1, R5, R6, R9
- Done when: 建構／反序列化即拒絕 scheme／chain／slot／expected identity 任一不符；公開資料無秘密、無 control 形狀；v1 舊向量與 constructor 不變；v2 固定向量一致；CLI-facing 型別 compile_fail 不可取得 control／key 操作；不改 persistence schema。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test signer_protocol_data`
### P06 catalog、fixture、schema 與驗證腳本凍結基線（R1, R2, R3, R4, R9）
- Group: 前置工作
- Contract: yes
- Contract outputs: 唯讀 oracle 基線契約：五份 contracts/positions/*.json、contracts/position/tx-output-v2.schema.json、contracts/bridge/bridge-output-v1.schema.json、fixtures/**、scripts/validate_{bridge,iris_http,evm_submit,evm_reconcile}_fixtures.py、scripts/validate-agent-plugin.py 的內容與版本字串不可被本遷移改寫；以既有驗證腳本與既有 data 測試作基線核對（不新增測試檔、不改任何契約檔內容）。
- Contract inputs: contracts/**、fixtures/**、scripts/validate_*.py（全部唯讀）、既有 data crate 既有測試。
- Depends on: none
- Files: 不修改任何檔案（唯讀驗證；不改 contracts/**、fixtures/**、scripts/**、D/AGENTS.md、docs/**）
- R#: R1, R2, R3, R4, R9
- Done when: 五個驗證腳本全數通過且只讀檔案；五份 catalog、兩個 schema、fixtures 與 scripts 無任何 diff；既有 data 測試全綠；不新增測試檔、不複製業務政策、不替代原業務 oracle、不寫檔。
- Verify: `python3 scripts/validate_bridge_fixtures.py && python3 scripts/validate_iris_http_fixtures.py && python3 scripts/validate_evm_submit_fixtures.py && python3 scripts/validate_evm_reconcile_fixtures.py && python3 scripts/validate-agent-plugin.py && cargo test --locked --offline -p uniclaviger-data --test data --test bridge_data --test position_data --test signer_protocol_data`

## Group: 實作工作（引用凍結契約；Contract: no）
I 系列對應 `architecture.md` §8 的 32 片（標「逐項」者已按架構每個所列操作拆成各自切片），另加 I33 整合閘門。每片 Depends on 只列必要前置契約與前一合法切片，不添加非必要依賴；實作切片必須依序合併，**實作工作最大並行度 1**（§8「前片通過才開下一片」）。
### I02a 命令辨識收斂至 terminal（R1, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: argv 命令辨識、help/version 分支與錯誤先後只由 P/terminal 的 ParseRoot／ShowHelp／ShowVersion 回答；Host 僅取得已辨識的命令與參數；bridge 先於 position、原別名、未知命令與缺參數的錯誤順序與退出碼不變。
- Contract inputs: P01 表單契約；P06 基線；既有 H/{main,position_cli,bridge_cli}、P/terminal/{input,position_input,bridge_input,lib} 行為。
- Depends on: P01, P06
- Files: H/src/{main.rs,position_cli.rs,bridge_cli.rs}；P/terminal/src/{input.rs,position_input.rs,bridge_input.rs,lib.rs}；H/tests/{position_cli,bridge_cli}；P/terminal/tests/{position_cli,bridge_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R6, R7, R8, R10
- Done when: 命令辨識只有 terminal 一個入口；刪 Host 重抄的 token／命令比對；help/version、別名、未知命令、參數短缺錯誤先後逐字不變；離線測試覆蓋全部命令與組合，非法參數零 signer／零 RPC；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test position_cli --test bridge_cli && cargo test --locked --offline -p uniclaviger-host --test position_cli --test bridge_cli`
### I02b 參數解析與拒絕矩陣收斂至 terminal（R1, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: position 與 bridge 的 option parser、值解析、互斥與拒絕矩陣只存在 P/terminal；刪除 Host 的 option_takes_value、無用 _outcome_alias／_error_anchor 等錨點與重複 token 掃描；原旗標組合、空白處理、數字邊界、digest 格式、--yes／TTY／stdin 拒絕與語法錯誤 stderr-only exit 2 不變。
- Contract inputs: P01、P06；I02a 已收斂的命令辨識結果。
- Depends on: P01, P06, I02a
- Files: H/src/{position_cli.rs,bridge_cli.rs}；P/terminal/src/{input.rs,position_input.rs,bridge_input.rs}；H/tests/{position_modes,position_cli,bridge_cli,legacy_write_lock}；P/terminal/tests/{position_cli,bridge_cli,contract,failure_injection}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R6, R7, R8, R10
- Done when: Host 不再解析或重判 option；_outcome_alias／_error_anchor 等無用錨點刪除；原 help、錯誤先後、空白、旗標互斥、--simulate-only／--execute／--confirm-digest 拒絕矩陣逐條保留；非法輸入零 signer／RPC／store 效果；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test position_cli --test bridge_cli --test contract --test failure_injection && cargo test --locked --offline -p uniclaviger-host --test position_modes --test bridge_cli --test bridge_compatibility`
### I02c Signer flag 解析與路徑驗證收斂至 terminal（R1, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: signer socket 旗標與環境解析文法、--signer-socket 絕對路徑／長度／空白／NUL 檢查、只在 execute 使用且 execute > env 優先、模擬與唯讀不解析 signer 的規則只由 terminal 的文法與 Host runtime 提供參數；CLI 不讀 control 或不碰 Signer Host。
- Contract inputs: P01、P06；I02a／I02b 的 terminal 解析契約。
- Depends on: P01, P06, I02a, I02b
- Files: H/src/{signer_socket.rs,main.rs,position_cli.rs,bridge_cli.rs}；P/terminal/src/{input.rs,position_input.rs,bridge_input.rs}；H/tests/{bridge_compatibility,legacy_write_lock,signer_boundary_audit}；P/terminal/tests/position_cli.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R5, R6, R7, R8, R10
- Done when: signer flag 文法與檢查只有 terminal 一處；模擬／唯讀命令零 signer socket 連線；execute 讀 env、明示值優先；錯誤先後與退出碼不變；CLI 仍不 link OpenSSL、不出現 control 協議；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_compatibility --test legacy_write_lock --test signer_boundary_audit --test bridge_signer_socket`
### I03a Solana／查詢／倉位 endpoint 選擇收斂至 Host runtime（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Position RPC、Portfolio、Metrics 的 endpoint 來源（flag > env > 內建值）與格式驗證只由 Host runtime 決定；各 plugin 只收已驗證的單一 endpoint；刪重複選源、network 拒絕時零外連與 transport 錯誤分流不變。
- Contract inputs: P01、P06；P02 中立事實；既有 H/src/host/{endpoint,http,rpc,mod}.rs 與 P/rpc/src/position_read.rs。
- Depends on: P01, P02, P06, I02c
- Files: H/src/{main.rs,position_cli.rs,host/{mod.rs,endpoint.rs,http.rs,rpc.rs}}；P/rpc/src/position_read.rs；H/tests/{position_endpoint,acceptance}；H/src/host/rpc.rs 內測；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: position／query 每個讀取只有一個 endpoint 來源決策；格式驗證歸宿主；空白、錯網、429、同端點與退避序列不變；不借 bridge 或另一網路設定；未驗證／空 endpoint 零外連；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test position_endpoint --test acceptance --test position_cli`
### I03b Bridge EVM endpoint 選擇收斂至 Host runtime 與 EVM 適配（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Ethereum／Arbitrum endpoint 的 network-specific flag > env > 內建值、首個非空非法即拒、不 fallback、不讀 Solana 設定與 chain-id 核對留在唯一決策；P/evm 只驗證與使用收到 endpoint；刪 Host 與 plugin 重複選源。
- Contract inputs: P01、P04、P06；既有 H/src/{bridge_cli,host/{endpoint,http}}.rs 與 P/evm/src/endpoint.rs。
- Depends on: P01, P04, P06, I03a
- Files: H/src/{bridge_cli.rs,host/{endpoint.rs,http.rs,bridge_read.rs}}；P/evm/src/endpoint.rs；H/tests/bridge_endpoint；P/evm/tests/evm_endpoint；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 兩個 EVM 網路 endpoint 準確隔離、錯網／錯格式拒絕零外連；EVM/Iris 不借 Solana endpoint；既有 bridge_endpoint／evm_endpoint 斷言逐條不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_endpoint && cargo test --locked --offline -p uniclaviger-host --test bridge_endpoint`
### I03c Iris endpoint 選擇與 HTTP 分類收斂至 CCTP Iris 適配（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Iris endpoint（--iris-url > UNICLAVIGER_IRIS_URL > 內建）選擇與格式驗證只有一處；Iris GET headers、HTTP/HTML/shape/transport 分類與有界 diagnostics 留在 P/cctp 的 Iris 適配；Host 不再重複選源或改寫分類。
- Contract inputs: P01、P04、P06；既有 H/h/{endpoint,http}、P/cctp/src/iris.rs。
- Depends on: P01, P04, P06, I03b
- Files: H/src/{bridge_cli.rs,host/{endpoint.rs,http.rs,bridge_read.rs}}；P/cctp/src/iris.rs；H/tests/{bridge_endpoint,bridge_iris_capture,bridge_fault}；P/cctp/tests/iris_http_transport.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Iris endpoint 無跨網 fallback；403、非 JSON、shape mismatch、transport、rate limit 分類與 diagnostics 不變；原 iris fixture 驗證與測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-cctp --test iris_http_transport --test iris_attestation && cargo test --locked --offline -p uniclaviger-host --test bridge_endpoint --test bridge_iris_capture --test bridge_fault`
### I03d Portfolio／Metrics endpoint 與共用 HTTP 格式驗證收斂至適配（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Portfolio、Metrics 與其餘外部 GET 的 endpoint 選擇與格式驗證只有宿主一個來源；plugin 只收已驗證 URL 與 transport；刪除 plugin 內重複選源與 transport 業務分支。
- Contract inputs: P01、P02、P06；I03a 的宿主 endpoint 介面。
- Depends on: P01, P02, P06, I03c
- Files: H/src/host/{endpoint.rs,http.rs,mod.rs}；P/portfolio/src/{http.rs,wire.rs}；P/metrics/src/{http.rs,http_source.rs}；H/tests/{acceptance,wiring}；P/{portfolio,metrics}/tests/{contract,http_source}.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 端點來源與格式檢查不重複；預設值與環境優先次序不變；無效 URL 零外連；Portfolio／Metrics 原 fixture replay 與 contract 測試期望值不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-portfolio --test contract && cargo test --locked --offline -p uniclaviger-metrics --test contract --test http_source && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I03e Host 重試決策：RPC 倉位讀取移至 Host 表（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 倉位／查詢 RPC 讀取的 is_retryable、is_retryable_position_read／batch 等業務重試選擇集中在 Host 表；plugin 只回 typed 分類，不再決定是否重試；端點、退避、次數、期限與原零重試讀取不變。
- Contract inputs: P01、P02、P06；I03a 的單一 endpoint；既有 H/src/host/rpc.rs 與 P/rpc/src/position_read.rs。
- Depends on: P01, P02, P06, I03d
- Files: H/src/host/{rpc.rs,tasks.rs,mod.rs}；P/rpc/src/{task.rs,position_read.rs}；H/tests/position_endpoint；P/rpc/tests/{position_read,exchange}; H/src/host/rpc.rs 內測；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 重試選擇只有 Host 一處；所有原 GET 重試語意與次數逐條保留，不替原無重試 GET 增加 retry；plugin 不提供控制用 retryable；429／逾時／同端點序列不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test position_read --test exchange && cargo test --locked --offline -p uniclaviger-host --test position_endpoint --test acceptance`
### I03f Host 重試決策：EVM 讀取移至 Host 表（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: bridge EVM 讀取的 retry_evm 業務選擇移到 Host 表，刪 plugin EvmError::retryable 作為控制決策；原 EVM 讀取次數、退避、限流與錯網失敗分支不變。
- Contract inputs: P01、P04、P06；I03b 的 EVM endpoint 契約。
- Depends on: P01, P04, P06, I03e
- Files: H/src/host/{bridge_read.rs,bridge_write.rs,bridge.rs}；P/evm/src/{lib.rs,task.rs}；H/tests/{bridge_endpoint,bridge_fault,bridge_reconcile}；P/evm/tests/evm_endpoint.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: EVM 重試只由 Host 表決定；plugin 不提供 retryable 控制；限流、錯網、錯簽與可能送出分支不變；原 bridge_fault／bridge_reconcile 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_endpoint --test bridge_fault --test bridge_reconcile`
### I03g Host 重試決策：Solana 橋讀取移至 Host 表（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: bridge Solana 讀取的 retry_solana 業務選擇集中在 Host 表；plugin 只回傳單次觀察結果；原 Solana RPC 重試次數、端點不切換與無重試分支不變。
- Contract inputs: P01、P04、P06；I03f 的 Host 重試表。
- Depends on: P01, P04, P06, I03f
- Files: H/src/host/{bridge_read.rs,bridge_write.rs,bridge.rs}；P/rpc/src/{exchange.rs,task.rs}；P/tx-submit/src/{task.rs,rpc.rs}；H/tests/{bridge_fault,bridge_simulate_fixtures}；P/rpc/tests/exchange.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Solana 橋重試只有 Host 表；plugin／tx-submit 不藏重試；原模擬、送達與失敗分類不變；零額外外連；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test exchange && cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc && cargo test --locked --offline -p uniclaviger-host --test bridge_fault --test bridge_simulate_fixtures`
### I04a 兩程序時源集中：now／時鐘（R1, R3, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: CLI Host 與 Signer Host 各只有一個 runtime now 入口；單一邏輯事件取一次時間並傳給全部消費者；signer 用單調 elapsed，跨程序不互減時基；刪分散取時與直接拼接；原取時點、now 值、到期／回撥判斷與 fake clock 測試介面不變。
- Contract inputs: P01、P06；P02 中立事實；既有 H/src 與 S/src/{server,engine}.rs。
- Depends on: P01, P02, P06, I03g
- Files: H/src/{main.rs,position_cli.rs,bridge_cli.rs,host/{mod.rs,position.rs,bridge.rs,bridge_write.rs}}；S/src/{server.rs,engine.rs}；H/tests/{wiring,position_flow,bridge_flow}；H/tests/{position_support/clock.rs,bridge_support/clock.rs}；S/tests/{engine,event_account}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R4, R5, R6, R7, R8, R10
- Done when: CLI／Signer 各只有一個 now 入口且每事件只取一次；到期 299999／300000 邊界、時鐘倒退、TTL 與 idle／冷卻計時值不變；不新增排程或併發策略；fake clock 測試可重跑；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test wiring --test position_flow --test bridge_flow && cargo test --locked --offline -p uniclaviger-host-signer --test engine --test event_account`
### I04b 兩程序請求識別集中：request id（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: request id 的產生與傳遞只有 runtime 一處；保留原格式與產生時點；刪分散 NEXT 與呼叫端自行拼接；所有關聯事件只帶該回合 request id。
- Contract inputs: P01、P06；I04a 的 runtime 時間入口。
- Depends on: P01, P06, I04a
- Files: H/src/{main.rs,position_cli.rs,bridge_cli.rs,host/{mod.rs,position.rs,bridge.rs,bridge_write.rs}}；S/src/{server.rs,engine.rs}；H/tests/{wiring,bridge_fault,bridge_flow}；S/tests/{engine,e2e}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: request id 產生點與格式不變；Host／Signer 不各自拼接；同輪事件關聯一致；原 wiring／bridge_fault／S e2e 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test wiring --test bridge_fault --test bridge_flow && cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e`
### I04c nonce／交易序號申請集中（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 交易 nonce／序號的申請與配置只由各程序 runtime 提供，保留原產生時點與字節；刪呼叫端分散拼接與重算；不新增序號服務或策略。
- Contract inputs: P01、P04、P06；I04b 的 request id／runtime 入口。
- Depends on: P01, P04, P06, I04b
- Files: H/src/host/{bridge.rs,bridge_write.rs,bridge_read.rs}；P/evm/src/{nonce_gas.rs,task.rs}；S/src/{server.rs,engine.rs}；H/tests/{bridge_flow,bridge_fault,bridge_execute}；P/evm/tests/evm_codec.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: nonce 取得與使用只有 runtime 一處；同回合一致；原 EVM 交易編碼向量與 bridge_execute 斷言不變；不新增格式或欄位；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_codec && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_fault --test bridge_execute`
### I04d handle／資源申請集中（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Signer 與 CLI 的 handle／序號申請（含 event-account 配置 handle、資源識別）只由 runtime 發出；檔案暫名序號只作同鎖內資源識別；刪直接拼接與分散計數；原時序與失敗清理順序不變。
- Contract inputs: P01、P05、P06；I04c 的 runtime 申請介面。
- Depends on: P01, P05, P06, I04c
- Files: S/src/{server.rs,engine.rs,host_internal.rs}；H/src/host/{bridge.rs,bridge_write.rs,tasks/execution.rs}；S/tests/{engine,event_account}；H/tests/{bridge_flow,bridge_signer_socket}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: handle 申請只有 runtime 一處；重啟／碰撞／失敗清理行為不變；原 event_account 與 bridge_signer_socket 斷言保留；不留秘密或完整已簽交易；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test event_account && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_signer_socket`
### I05a wallet-binding：ValidateAddress 獨立操作機與清退（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ValidateAddress 一台獨立 task machine：Requested 收 Start 後按私有純判斷到 Succeeded(Address)／Refused(InvalidAddress、SensitiveInput)；只有此入口；地址准入純判斷留在 owner，Host 不再二判；原敏感輸入不回顯、公開地址規則與錯誤訊息不變。
- Contract inputs: P01、P02、P06；既有 C/wallet-binding/src/address.rs、binding_task.rs、results.rs、D/{shapes,contracts}。
- Depends on: P01, P02, P06, I04d
- Files: C/wallet-binding/src/{address.rs,lib.rs}；D/src/{shapes.rs,contracts.rs}；C/wallet-binding/tests/binding_task.rs；C/wallet-binding/tests/public_surface.rs；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ValidateAddress 有獨立 machine! 宣告且 open 關閉；非法地址與敏感輸入的錯誤種類／訊息與不回顯逐條保留；Host 無第二份地址判斷；public_surface 更新為同等嚴格；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-wallet-binding --test binding_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I05b wallet-binding：Bind 操作機與換址同意／條件寫接線（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Bind 一台機：Input→Validate→Read→(Confirm)→(Commit)→(Reread)，收有型別結果到 Bound、Unchanged、Declined／InvalidInput、StaleRevision、WriteFailed；換址同意、同址不寫、範圍隔離與條件提案只有此 owner；Host 只送事件與提交效果；刪 Host 二判、讀寫入口間重驗與舊結果轉接。
- Contract inputs: P01、P02、P06；I05a ValidateAddress 的答案契約；既有 binding.rs／binding_task.rs／h/{mod,machine,position_io,position}。
- Depends on: P01, P02, P06, I05a
- Files: C/wallet-binding/src/{binding.rs,binding_task.rs,results.rs,lib.rs}；D/src/{shapes.rs,contracts.rs}；H/src/host/{mod.rs,machine.rs,position_io.rs,position.rs}；C/wallet-binding/tests/{binding_flow,binding_task,public_surface}；H/tests/{acceptance,wiring,position_flow}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: Bind 機器表格完整關閉 open；原 bound／unchanged／declined／stale 案例與條件寫 CAS 前置不變；Host 不再驗證換址同意或重讀決定；原 binding_flow 有界窮舉測試保留並擴及新格；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-wallet-binding --test binding_flow --test binding_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring --test position_flow`
### I05c wallet-binding：View 操作機與唯讀範圍分離（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: View 一台機：Read→Found／Unbound／SettingUnreadable；範圍與可顯示事實純判斷只在此 owner；Host 只發 Read 許可並投影結果；View 無寫許可；刪 Host 對 unbound／不可讀分支的重判。
- Contract inputs: P01、P02、P06；I05b 的 binding 狀態與結果契約。
- Depends on: P01, P02, P06, I05b
- Files: C/wallet-binding/src/{binding.rs,binding_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,machine.rs,position_io.rs,position.rs}；C/wallet-binding/tests/{binding_flow,binding_task,public_surface}；H/tests/{acceptance,wiring,position_flow}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: View 有獨立機且無 Commit 許可；Found／Unbound／SettingUnreadable 原輸出與錯誤不變；view/show 命令零寫入；原測試斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-wallet-binding --test binding_flow --test binding_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring --test position_flow`
### I05d wallet-binding：Unbind 操作機與只清目前範圍（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Unbind 一台機：Read→(Commit)→(Reread)，收 Cleared、Unbound／Conflict、WriteFailed；只清目前範圍與條件寫失敗處理只有此 owner；Host 只送事件與提交；刪舊 unbind 判斷與重讀分支。
- Contract inputs: P01、P02、P06；I05c 的 View 讀取契約。
- Depends on: P01, P02, P06, I05c
- Files: C/wallet-binding/src/{binding.rs,binding_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,machine.rs,position_io.rs,position.rs}；C/wallet-binding/tests/{binding_flow,binding_task,public_surface}；H/tests/{acceptance,wiring,position_flow}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: Unbind 機 open 關閉；cleared／unbound／conflict／write failed 與原 CAS 清理次序不變；範圍隔離不變；Host 無第二決策；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-wallet-binding --test binding_flow --test binding_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring --test position_flow`
### I05e wallet-binding：ResolveWallet 操作機與指定錢包不改綁定（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ResolveWallet 一台機：有明示值時純 Select，否則 Read；答案 Selected／Unbound／SettingUnreadable；指定值優先、不反寫；刪 Host 分散的明示錢包分支與 position/query 各自重判。
- Contract inputs: P01、P02、P06；I05a–I05d 的 binding 契約。
- Depends on: P01, P02, P06, I05d
- Files: C/wallet-binding/src/{binding.rs,binding_task.rs,results.rs,lib.rs}；D/src/{shapes.rs,contracts.rs}；H/src/host/{mod.rs,machine.rs,position_io.rs,position.rs}；C/wallet-binding/tests/{binding_flow,binding_task,public_surface}；H/tests/{acceptance,wiring,position_flow}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ResolveWallet 只有一機一入口；明示錢包不反寫綁定、查詢目標固定；未綁定與不可讀分支原錯誤不變；刪舊分支；原 binding_flow／acceptance／wiring 斷言逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-wallet-binding --test binding_flow --test binding_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring --test position_flow`
### I06a store／terminal：讀綁定讀取操作機與一次效果（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: store 的 ReadBinding 與 terminal 的讀取輸入各自一機；鎖內讀取、版本檢查、absent／corrupt／insecure 結果由 store 唯一回答；Host 只送一次效果並接有型別結果；刪提案再決策與空轉 runner 方法。
- Contract inputs: P01、P02、P06；I05 系列的 binding 操作契約。
- Depends on: P01, P02, P06, I05e
- Files: P/store/src/{lib.rs,setting.rs,task.rs}；P/terminal/src/{input.rs,task.rs}；P/store/tests/{contract,failure_injection,record_replay}；P/terminal/tests/{contract,failure_injection,record_replay}；H/tests/wiring.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 讀綁定只有 store task machine 外部入口；宿主只發一次讀取許可；範圍隔離、版本與錯誤分類不變；刪空轉方法與重判；原 record_replay 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-terminal --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-host --test wiring`
### I06b store／terminal：確認操作機與輸入授權邊界（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 換址確認由 terminal 的 ConfirmRebind 操作機回答（ReadInput、ReadAnswer 各一次，Candidate／Yes／No／Cancelled、InvalidInput）；Host 只接答案；刪 Host 直接讀輸入或重判確認；不恢復已停用 v1 TTY 確認途徑。
- Contract inputs: P01、P06；I06a 的讀取契約與 I05b 的換址同意語意。
- Depends on: P01, P06, I06a
- Files: P/store/src/{lib.rs,setting.rs,task.rs}；P/terminal/src/{input.rs,task.rs}；P/store/tests/{contract,failure_injection,record_replay}；P/terminal/tests/{contract,failure_injection,record_replay}；H/tests/wiring.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 確認只有 terminal 操作機一入口；Yes／No／取消與無輸入拒絕不變；v1 TTY 路徑不可執行；原 confirmation 案例保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-store --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-host --test wiring`
### I06c store／terminal：條件寫操作機與 CAS 唯一 writer（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: CommitBinding 條件寫只有 store 的 HostExclusiveSharedWrite task machine 回答 LockedCompareWrite→Committed／Corrupt、RevisionConflict、Insecure；鎖內比較與原子替換、清理次序不變；Host 只發一次效果；刪 Host 提案再決策與舊結果轉接。
- Contract inputs: P01、P02、P06；I06a／I06b 與 I05b 的 ConditionalWriteProposal 契約。
- Depends on: P01, P02, P06, I06b
- Files: P/store/src/{lib.rs,setting.rs,task.rs}；P/terminal/src/{input.rs,task.rs}；H/src/host/tasks.rs；P/store/tests/{contract,failure_injection,record_replay}；P/terminal/tests/{contract,failure_injection,record_replay}；H/tests/wiring.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 條件寫唯一入口與唯一 host writer；CAS 成功／衝突／損壞／不安全與原子替換逐條保留；雙 writer 或重放覆寫拒絕；原 record_replay／failure_injection 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-terminal --test contract --test failure_injection --test record_replay && cargo test --locked --offline -p uniclaviger-host --test wiring`
### I07 catalog 解碼移入 store 靜態資源適配（R1, R2, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 五份 contracts/positions/*.json 的唯一解碼、版本／欄位／小數／來源／語意查詢移入 P/store crate 的獨立靜態資源適配（LoadVersions、LoadFieldCatalog、LoadDecimals、LoadSources、LoadSemantics 各自成機）；Host 傳中立版本與值；欄位適用性歸 reconcile；刪 shared load_*、全局索引行為與重抄對照；五檔內容原樣唯讀。
- Contract inputs: P01、P02、P03、P06；D/src/positions.rs 既值；contracts/positions/*.json（唯讀）。
- Depends on: P01, P02, P03, P06, I06c
- Files: D/src/positions.rs；P/store/src/lib.rs；P/store/tests/contract.rs；C/task-contract/tests/contracts.rs；D/tests/data.rs；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R9, R10
- Done when: catalog 解碼只有 store 一入口；shared 不再有 load_* 與索引行為；五檔 byte-identical；版本、欄位、單位、精確小數與 pending 缺口案例不變；Host 不直接解析 catalog；原 contract／data／acceptance 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test contract && cargo test --locked --offline -p uniclaviger-data --test data && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I08a positions-query：FreezeTarget 固定目標操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: FreezeTarget 一台機：固定 wallet、scope、revision、request；答案 Target／Unbound、SettingError；改綁後目標不變、錯序與取消不交完整報告；刪 Host 與查詢層對目標的再判斷。
- Contract inputs: P01、P02、P06；I05e 的 ResolveWallet 契約。
- Depends on: P01, P02, P06, I07
- Files: C/positions-query/src/{query/mod.rs,query/session.rs,query_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs,machine.rs}；C/positions-query/tests/query_task.rs；C/positions-query/src/tests/query.rs；H/tests/{acceptance,wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: FreezeTarget 獨立成機且 open 關閉；目標凍結值與版本關聯保留；Host 不私自重取目標；原 query_task／src query 測試斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I08b positions-query：Portfolio 補值需求與回覆關聯（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 以中立需求取代 QueryDispatch::Portfolio；Portfolio 補值需求與回覆事件關聯由查詢 owner 回答；異請求／遲到回覆不納入，取消按原規則；刪 Host 欄位判斷與直接 dispatch 分支。
- Contract inputs: P01、P02、P06；I08a FreezeTarget 契約。
- Depends on: P01, P02, P06, I08a
- Files: C/positions-query/src/{query/mod.rs,query/session.rs,query_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs,machine.rs}；C/positions-query/tests/{query_task,public_surface}；C/positions-query/src/tests/query.rs；H/tests/{acceptance,wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: Portfolio 補值以中立需求驅動，無 TaskKind 或 Portfolio 名詞進入元件契約；錯序、遲到、重複、取消皆拒絕或忽略且不發第二效果；原 acceptance／query 斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I08c positions-query：Metrics 補值需求與回覆關聯（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 以中立需求取代 QueryDispatch::Metrics；Metrics 五類補值需求與回覆關聯由查詢 owner 回答；保留原欄位判斷／適用性移交 reconcile 的邊界；刪 Host 直接 dispatch。
- Contract inputs: P01、P02、P06；I08b 的中立需求形式。
- Depends on: P01, P02, P06, I08b
- Files: C/positions-query/src/{query/mod.rs,query/session.rs,query_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs,machine.rs}；C/positions-query/tests/{query_task,public_surface}；C/positions-query/src/tests/query.rs；H/tests/{acceptance,wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: Metrics 補值需求為中立類型；回覆錯序／重複／取消不污染結果；原 acceptance、query_task 斷言逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I08d positions-query：Klend 帳戶證據需求與回覆關聯（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 以中立需求取代 QueryDispatch::Klend；帳戶掃描需求（BaseSections→AccountEvidence）與回覆關聯由查詢 owner 回答；保留「證據不足不能報空倉」；刪 Host 直接 dispatch 與欄位補判。
- Contract inputs: P01、P02、P06；I08c 的中立需求形式。
- Depends on: P01, P02, P06, I08c
- Files: C/positions-query/src/{query/mod.rs,query/session.rs,query_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs,machine.rs}；C/positions-query/tests/{query_task,public_surface}；C/positions-query/src/tests/query.rs；H/tests/{acceptance,wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: Klend 需求中立且唯一入口；帳戶證據缺席不會變成空集合；錯序／取消／關聯錯誤按原契約；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I08e positions-query：補值收尾、回覆關聯與取消（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: QueryPositions 的 (Supplement)→Reconcile→Seal 收尾、回覆關聯、忽略陳舊答覆與取消語意只由查詢 owner 回答；刪 Host 殘餘補值／取消判斷；原取消不交完整報告、錯序拒絕不變。
- Contract inputs: P01、P02、P06；I08a–I08d 的操作契約。
- Depends on: P01, P02, P06, I08d
- Files: C/positions-query/src/{query/mod.rs,query/session.rs,query_task.rs,results.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs,machine.rs}；C/positions-query/tests/{query_task,public_surface}；C/positions-query/src/tests/query.rs；H/tests/{acceptance,wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 補值收尾與回覆關聯只有 owner 一處；陳舊答覆、重複與取消原案例逐條保留；Host 只接有型別事件；公開面只露 task 入口；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test wiring`
### I09a Portfolio：八區讀取唯一操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Portfolio 的 ReadSections 一台機（Get→Sections、Partial／BadShape、MissingSection）；一次 GET 八區翻譯、來源缺口與原快取範圍只有此 owner；刪 Host 直達 lookup、重複翻譯與欄位判斷。
- Contract inputs: P01、P02、P06；I03d 的 endpoint／HTTP 契約。
- Depends on: P01, P02, P06, I08e
- Files: P/portfolio/src/{reader.rs,wire.rs,json.rs,http.rs,task.rs,lib.rs}；H/src/host/{tasks.rs,http.rs}；P/portfolio/tests/{contract,failure_injection,portfolio,record_replay,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 八區讀取只有一台機一入口；原文翻譯與缺口原因不變；Host 不再判欄位；原 portfolio／contract／failure_injection／record_replay 期望值不改；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-portfolio --test contract --test failure_injection --test portfolio --test record_replay && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I09b Metrics：ReadObligationPnl 補值操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadObligationPnl 一台機（Get→Fields、NotProvided／WrongUnit、UnknownPeriod、BadShape）；欄位、計價與品質判斷留在 metrics；刪 Host 直達 lookup 與重複翻譯。
- Contract inputs: P01、P02、P06；I09a 的來源模式。
- Depends on: P01, P02, P06, I09a
- Files: P/metrics/src/{lib.rs,http_source.rs,http.rs,task.rs}；H/src/host/{tasks.rs,http.rs}；P/metrics/tests/{contract,failure_injection,http_source,metrics,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ObligationPnl 成獨立機且 open 關閉；單位錯、未知期、壞形狀與缺值原因不變；原 metrics／http_source／contract 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-metrics --test contract --test failure_injection --test http_source --test metrics && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I09c Metrics：ReadVaultPnl 補值操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadVaultPnl 一台機；欄位、計價與品質判斷只在此 owner；刪 Host 對 VaultPnl 的判定與重複翻譯；缺口與失敗語意不變。
- Contract inputs: P01、P02、P06；I09b 的 Metrics 操作契約。
- Depends on: P01, P02, P06, I09b
- Files: P/metrics/src/{lib.rs,http_source.rs,http.rs,task.rs}；H/src/host/{tasks.rs,http.rs}；P/metrics/tests/{contract,failure_injection,http_source,metrics,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: VaultPnl 獨立機且無 Host 判斷；原失敗、缺值、品質與輸出斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-metrics --test contract --test failure_injection --test http_source --test metrics && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I09d Metrics：ReadVaultMetrics 補值操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadVaultMetrics 一台機；欄位、計價與品質判斷只在此 owner；刪 Host 對 VaultMetrics 的判定與重複翻譯；缺口與失敗語意不變。
- Contract inputs: P01、P02、P06；I09c 的 Metrics 操作契約。
- Depends on: P01, P02, P06, I09c
- Files: P/metrics/src/{lib.rs,http_source.rs,http.rs,task.rs}；H/src/host/{tasks.rs,http.rs}；P/metrics/tests/{contract,failure_injection,http_source,metrics,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: VaultMetrics 獨立機且無 Host 判斷；原失敗、缺值、品質與輸出斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-metrics --test contract --test failure_injection --test http_source --test metrics && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I09e Metrics：ReadLiquidityPnl 補值操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadLiquidityPnl 一台機；欄位、計價與品質判斷只在此 owner；刪 Host 判定與重複翻譯；缺口與失敗語意不變。
- Contract inputs: P01、P02、P06；I09d 的 Metrics 操作契約。
- Depends on: P01, P02, P06, I09d
- Files: P/metrics/src/{lib.rs,http_source.rs,http.rs,task.rs}；H/src/host/{tasks.rs,http.rs}；P/metrics/tests/{contract,failure_injection,http_source,metrics,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: LiquidityPnl 獨立機且無 Host 判斷；原失敗、缺值、品質與輸出斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-metrics --test contract --test failure_injection --test http_source --test metrics && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I09f Metrics：ReadStrategyMetrics 補值操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadStrategyMetrics 一台機；欄位、計價與品質判斷只在此 owner；刪 Host 判定與重複翻譯；五類補值自此各有獨立機；缺口與失敗語意不變。
- Contract inputs: P01、P02、P06；I09e 的 Metrics 操作契約。
- Depends on: P01, P02, P06, I09e
- Files: P/metrics/src/{lib.rs,http_source.rs,http.rs,task.rs}；H/src/host/{tasks.rs,http.rs}；P/metrics/tests/{contract,failure_injection,http_source,metrics,public_surface}；H/tests/acceptance.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: StrategyMetrics 獨立機且無 Host 判斷；原失敗、缺值、品質與輸出斷言不變；五個補值操作各自有機且只有一入口；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-metrics --test contract --test failure_injection --test http_source --test metrics && cargo test --locked --offline -p uniclaviger-host --test acceptance`
### I10a rpc／klend：ScanAccounts 掃描操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ScanAccounts 一台機，回應頁面、游標、context／slot 下限與完整或缺席證據；klend 掃描由 Host 轉交讀取事件，不再經回呼間接驅動其他操作；刪重複解碼與回呼路線。
- Contract inputs: P01、P02、P06；I03e 的讀取重試表。
- Depends on: P01, P02, P06, I09f
- Files: P/rpc/src/{exchange.rs,position_read.rs,task.rs,lib.rs}；P/klend/src/{read.rs,query_read.rs,rpc.rs,layout.rs,fixed.rs}；H/src/host/{rpc.rs,tasks.rs}；P/rpc/tests/{exchange,state_machine,position_read,contract,public_surface}；P/klend/tests/{contract,failure_injection}；P/klend/src/tests/{record_replay,vendor_vectors}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ScanAccounts 成獨立機且 open 關閉；游標、slot、缺頁、截斷、精度與缺席證據不變；無 plugin 互呼或回呼驅動；原 rpc／klend 測試保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test exchange --test state_machine --test position_read --test contract && cargo test --locked --offline -p uniclaviger-klend --test contract --test failure_injection`
### I10b rpc／klend：ReadAccount 帳戶讀取操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadAccount 一台機，回傳帳戶內容或缺席證據；帳戶解碼由 klend 對應機器回答；刪經回呼間接驅動與 Host 重判欄位；欄位與精度不變。
- Contract inputs: P01、P02、P06；I10a 的掃描契約。
- Depends on: P01, P02, P06, I10a
- Files: P/rpc/src/{exchange.rs,position_read.rs,task.rs,lib.rs}；P/klend/src/{read.rs,query_read.rs,rpc.rs,layout.rs,fixed.rs}；H/src/host/{rpc.rs,tasks.rs}；P/rpc/tests/{exchange,state_machine,position_read,contract,public_surface}；P/klend/tests/{contract,failure_injection}；P/klend/src/tests/{record_replay,vendor_vectors}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ReadAccount 成獨立機；缺失帳戶與壞形狀、owner／資料長度失敗分類不變；無 callback 驅動；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test exchange --test position_read --test state_machine && cargo test --locked --offline -p uniclaviger-klend --test contract --test failure_injection`
### I10c rpc／klend：ReadBatch 單批帳戶讀取操作機（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadBatch 一台機，單批帳戶需求與回應關聯；保留同一最終 B 批次與 Clock 的 slot 一致性；刪重複批次分組與回呼路線；錯序、截斷與不一致批次拒絕。
- Contract inputs: P01、P02、P06；I10b 的帳戶契約。
- Depends on: P01, P02, P06, I10b
- Files: P/rpc/src/{exchange.rs,position_read.rs,task.rs,lib.rs}；P/klend/src/{read.rs,query_read.rs,rpc.rs,layout.rs,fixed.rs}；H/src/host/{rpc.rs,tasks.rs}；P/rpc/tests/{exchange,state_machine,position_read,contract,public_surface}；P/klend/tests/{contract,failure_injection,position_batch}；P/klend/src/tests/{record_replay,vendor_vectors}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: ReadBatch 成獨立機；批次完整性、slot 下限與缺席證據不變；無 callback 驅動或 plugin 互呼；原 position_batch 與 record_replay 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test exchange --test position_read --test state_machine && cargo test --locked --offline -p uniclaviger-klend --test contract --test failure_injection --test position_batch`
### I10d rpc／klend：查詢解碼與 ReadTransaction 操作機（R1, R2, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadTransaction／查詢解碼按 §2 由對應機器回答（交易、帳戶與查詢結果分類）；klend layout／fixed 解碼留在 klend；刪 Host 猜測與重複解碼；不新增交易建構或外部效果。
- Contract inputs: P01、P02、P06；I10c 的批次契約。
- Depends on: P01, P02, P06, I10c
- Files: P/rpc/src/{exchange.rs,position_read.rs,task.rs,lib.rs}；P/klend/src/{read.rs,query_read.rs,rpc.rs,layout.rs,fixed.rs}；H/src/host/{rpc.rs,tasks.rs}；P/rpc/tests/{exchange,state_machine,position_read,contract,public_surface}；P/klend/tests/{contract,failure_injection}；P/klend/src/tests/{record_replay,vendor_vectors}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R6, R7, R8, R10
- Done when: 查詢解碼只有對應機器一入口；原 vendor vectors 與 record replay 期望值不變；Host 無重複解碼或錯誤猜測；無新增對外效果；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-rpc --test contract --test exchange --test state_machine && cargo test --locked --offline -p uniclaviger-klend --test contract --test failure_injection`
### I11a position-reconcile：歸屬（同帳戶跨來源身分）搬遷（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 歸屬與同帳戶跨來源身分判斷只由 C/position-reconcile 的 ReconcilePositions 操作回答；正式查詢改由 reconcile 接線（H/Cargo.toml 正式依賴）；刪 seal 對應分支或 reconcile 重複式；同一帳戶只出一次。
- Contract inputs: P01、P02、P06；既有 C/positions-query/query/seal、C/position-reconcile/reconcile/*、H/Cargo.toml。
- Depends on: P01, P02, P06, I10d
- Files: C/position-reconcile/src/{reconcile/mod.rs,reconcile/session.rs,reconcile/requirements.rs,reconcile/tests.rs,lib.rs}；C/positions-query/src/query/seal.rs；H/Cargo.toml；C/position-reconcile/tests/{reconcile_flow,public_surface}；C/positions-query/tests/{query_task,public_surface}；H/tests/{acceptance,contract_suite}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 歸屬只有 reconcile 一處；重複式與 seal 分支同片刪除；同帳戶只出一次；原 reconcile_flow／query_task／contract_suite 斷言保留；兩份對同一輸入矛盾期望則標未證回報，不逕自放寬；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow --test public_surface && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I11b position-reconcile：鍵正規化搬遷（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 鍵正規化（識別、範圍、欄位鍵）只由 reconcile 對應操作回答；刪 seal 與 reconcile 重複正規化式；原鍵與來源保留。
- Contract inputs: P01、P02、P06；I11a 的歸屬契約。
- Depends on: P01, P02, P06, I11a
- Files: C/position-reconcile/src/{reconcile/mod.rs,reconcile/session.rs,reconcile/requirements.rs,reconcile/tests.rs,lib.rs}；C/positions-query/src/query/seal.rs；C/position-reconcile/tests/{reconcile_flow,public_surface}；C/positions-query/tests/{query_task,public_surface}；H/tests/{acceptance,contract_suite}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 鍵正規化只有 reconcile 一處；原鍵、來源與排序不變；重複式刪除；原測試逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I11c position-reconcile：同值合併搬遷（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 同值合併與去重只由 reconcile 對應操作回答；來源佐證保留與合併鍵語意不變；刪 seal 重複合併式。
- Contract inputs: P01、P02、P06；I11b 的鍵契約。
- Depends on: P01, P02, P06, I11b
- Files: C/position-reconcile/src/{reconcile/mod.rs,reconcile/session.rs,reconcile/requirements.rs,reconcile/tests.rs,lib.rs}；C/positions-query/src/query/seal.rs；C/position-reconcile/tests/{reconcile_flow,public_surface}；C/positions-query/tests/{query_task,public_surface}；H/tests/{acceptance,contract_suite}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 同值合併只有 reconcile 一處；相同觀察合併佐證、不同來源不合併衝突；原 fixture 與 acceptance 斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I11d position-reconcile：衝突判斷搬遷（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 衝突（WithConflicts）判定只由 reconcile 對應操作回答；衝突雙方及來源不丟；刪 seal 重複衝突式；原分歧與 Unmappable／TargetMismatch 失敗不變。
- Contract inputs: P01、P02、P06；I11c 的合併契約。
- Depends on: P01, P02, P06, I11c
- Files: C/position-reconcile/src/{reconcile/mod.rs,reconcile/session.rs,reconcile/requirements.rs,reconcile/tests.rs,lib.rs}；C/positions-query/src/query/seal.rs；C/position-reconcile/tests/{reconcile_flow,public_surface}；C/positions-query/tests/{query_task,public_surface}；H/tests/{acceptance,contract_suite}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 衝突判斷只有 reconcile 一處；衝突雙方及來源完整保留；原衝突向量與失敗分類不變；無 Host 重判；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow --test public_surface && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I11e position-reconcile：欄位適用性搬遷（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 欄位適用性（欄位屬於哪些產品／帳戶、何者適用）只由 reconcile 對應操作回答；欄位適用性與查詢缺口分離；刪 seal 與 Host 重複適用性判斷；原 Unmappable／缺欄語意不變。
- Contract inputs: P01、P02、P03、P06；I11d 的衝突契約。
- Depends on: P01, P02, P03, P06, I11d
- Files: C/position-reconcile/src/{reconcile/mod.rs,reconcile/session.rs,reconcile/requirements.rs,reconcile/tests.rs,lib.rs}；C/positions-query/src/query/seal.rs；D/src/contracts.rs；C/position-reconcile/tests/{reconcile_flow,public_surface}；C/positions-query/tests/{query_task,public_surface}；H/tests/{acceptance,contract_suite}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 欄位適用性只有 reconcile 一處；unmapped／缺口與空集合語意不變；若兩處對同輸入期望矛盾先隔離回報；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow --test public_surface && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I12 SealReport 單一封報來源與 terminal 投影（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Complete／Partial／Error 與 InvalidEvidence 只由 C/positions-query 的 SealReport 操作回答；覆蓋、空集合證據、缺口與穩定排序只此一處；刪 terminal render 與 Host 對空倉／缺口的第二判斷；terminal 只投影封存答案；文字與 JSON 同源。
- Contract inputs: P01、P02、P06；I11e 的歸屬／衝突契約。
- Depends on: P01, P02, P06, I11e
- Files: C/positions-query/src/query/seal.rs；D/src/{shapes.rs,contracts.rs}；P/terminal/src/{render.rs,render/tests.rs,task.rs}；H/src/host/mod.rs；H/tests/{acceptance,contract_suite}；P/terminal/tests/{record_replay,position_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 封報判斷只有 SealReport 一處，Host／render 無第二判斷；完整空、partial、error、stable 排序、文字與 JSON 既有 mutation 案例逐條保留；terminal 投影只認封存答案；結構斷言更新；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task && cargo test --locked --offline -p uniclaviger-terminal --test record_replay --test position_cli && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite`
### I13a KLend final B 讀取與單批證據（R1, R2, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 倉位「最終 B」帳戶批次讀取只由 klend 的 ReadSnapshot／CollectPositions 操作回答；同批 Clock、slot 下限、缺席證據保留；撤 read_observed 舊委派與 read_position_snapshot 預設回退；不保留第二讀取入口。
- Contract inputs: P01、P02、P06；I10d 的批次讀取契約。
- Depends on: P01, P02, P03, P06, I12
- Files: H/src/position_cli.rs；H/src/host/{position.rs,position_io.rs,rpc.rs}；P/klend/src/{lib.rs,observed.rs,collateral/snapshot.rs,position_oracle.rs}；P/scope/src/{task.rs,decode.rs,layout.rs,lib.rs}；D/src/oracle.rs；P/klend/tests/{position_batch,position_oracle}；P/scope/tests/{decode,state_machine}；H/tests/{position_scope_capture,position_scope_cli,position_scope_wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R6, R7, R8, R10
- Done when: final B 讀取只有一入口；舊 read_observed 委派與預設回退刪除；同批 Clock、缺席、錯 owner 與舊價拒絕不變；原 position_batch／position_scope_* 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_batch --test position_oracle && cargo test --locked --offline -p uniclaviger-scope --test decode --test state_machine && cargo test --locked --offline -p uniclaviger-host --test position_scope_capture --test position_scope_cli --test position_scope_wiring`
### I13b KLend 價格需求（PriceDemand）（R1, R2, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 價格需求與單段 spot／TWAP 解碼要求只由 klend 的 DescribePrices／read 操作回答；scope 只解指定批次；撤偽造 NoExternalDecode doubles 預設，保留實際 replay；原 scope 拒絕分支不變。
- Contract inputs: P01、P02、P03、P06；I13a 的 final B 契約。
- Depends on: P01, P02, P03, P06, I13a
- Files: H/src/position_cli.rs；H/src/host/{position.rs,position_io.rs,rpc.rs}；P/klend/src/{lib.rs,observed.rs,collateral/snapshot.rs,position_oracle.rs}；P/scope/src/{task.rs,decode.rs,layout.rs,lib.rs}；D/src/oracle.rs；P/klend/tests/{position_batch,position_oracle}；P/scope/tests/{decode,state_machine}；H/tests/{position_scope_capture,position_scope_cli,position_scope_wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R6, R7, R8, R10
- Done when: 價格需求只有 klend 一處、解碼只有 scope 一處；偽造 NoExternalDecode doubles 預設移除；單段／多段／Switchboard／錯 owner／stale 分支逐條保留；原 replay 與 scope 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_oracle && cargo test --locked --offline -p uniclaviger-scope --test decode --test state_machine && cargo test --locked --offline -p uniclaviger-host --test position_scope_capture --test position_scope_wiring`
### I13c KLend 價格解碼與拒絕分支（R1, R2, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: scope 的 DecodePrices 操作機只解指定批次 feed、spot／TWAP 與時間證據；WrongOwner、InvalidLayout、UnsupportedIndex、Stale 分支保留；刪 klend 與 Host 的重複解碼；不新增外部讀取。
- Contract inputs: P01、P02、P03、P06；I13b 的價格需求契約。
- Depends on: P01, P02, P03, P06, I13b
- Files: H/src/position_cli.rs；H/src/host/{position.rs,position_io.rs,rpc.rs}；P/klend/src/{lib.rs,observed.rs,collateral/snapshot.rs,position_oracle.rs}；P/scope/src/{task.rs,decode.rs,layout.rs,lib.rs}；D/src/oracle.rs；P/klend/tests/position_oracle.rs；P/scope/tests/{decode,state_machine,public_surface}；H/tests/{position_scope_capture,position_scope_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R6, R7, R8, R10
- Done when: 價格解碼只有 scope 一處；既有 owner、layout、index、stale 與拒絕分支逐條保留；pyth／Switchboard 仍拒絕；無重複解碼；結構斷言更新；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-scope --test decode --test state_machine --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_scope_capture --test position_scope_cli`
### I14a DepositCollateral：協議算量與產品准入分離（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: DepositCollateral 與 PlanDeposit：意圖、入金單位、允許無既有倉位的條件、增量與風險准入由 write-transaction 的對應操作回答；klend 只算協議量與構造含證據計畫；刪相鄰 caller 重算與未用 alias；原 insufficient amount／InvalidTarget／風險拒絕不變。
- Contract inputs: P01、P03、P06；I13c 的證據契約。
- Depends on: P01, P03, P06, I13c
- Files: P/klend/src/{position.rs,position_core.rs,position_risk.rs,position_deposit.rs,collateral.rs}；C/write-transaction/src/position_policy.rs；D/src/position.rs；P/klend/tests/{position_core,position_risk,position_deposit}；H/tests/{position_cases/deposit,position_cases/mainnet,position_replay}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Deposit 意圖／准入只有一個 owner、協議算量只有 klend 一入口；原 amount、floor、淨額、風險與拒絕案例逐條保留；無 caller 重算；計畫只經含證據入口；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_core --test position_risk --test position_deposit && cargo test --locked --offline -p uniclaviger-host --test position_replay`
### I14b WithdrawCollateral：協議算量與產品准入分離（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: WithdrawCollateral 與 PlanWithdrawal：指定量或 --all、回收下限與 LimitExceeded／InsufficientCollateral 由 owner 回答；klend 只算協議量與含證據計畫；刪 caller 重算與 alias；原計算與拒絕不變。
- Contract inputs: P01、P03、P06；I14a 的 deposit 分離模式。
- Depends on: P01, P03, P06, I14a
- Files: P/klend/src/{position.rs,position_core.rs,position_risk.rs,position_withdraw.rs,collateral.rs}；C/write-transaction/src/position_policy.rs；D/src/position.rs；P/klend/tests/{position_core,position_risk,position_withdraw}；H/tests/{position_cases/withdraw,position_replay}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Withdraw 意圖／准入唯一 owner；--all 與回收下限、limit exceeded、insufficient collateral 原案例保留；無 caller 重算；原 position_withdraw 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_core --test position_risk --test position_withdraw && cargo test --locked --offline -p uniclaviger-host --test position_replay`
### I14c Repay：協議算量與產品准入分離（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Repay 與 PlanRepayment：固定最大扣款、NoDebt、DebitExceeded 與還款結果由 owner 回答；klend 只算協議量與含證據計畫；刪 caller 重算與 alias；原拒絕與數值不變。
- Contract inputs: P01、P03、P06；I14b 的 withdraw 分離模式。
- Depends on: P01, P03, P06, I14b
- Files: P/klend/src/{position.rs,position_core.rs,position_risk.rs,position_repay.rs,collateral.rs}；C/write-transaction/src/position_policy.rs；D/src/position.rs；P/klend/tests/{position_core,position_risk,position_repay}；H/tests/{position_cases/repay,position_replay}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Repay 意圖／准入唯一 owner；NoDebt、DebitExceeded 與最大扣款語意保留；無 caller 重算；原 position_repay 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_core --test position_risk --test position_repay && cargo test --locked --offline -p uniclaviger-host --test position_replay`
### I14d Borrow：協議算量與產品准入分離（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Borrow 與 PlanBorrow：已有抵押、新借款標的、淨收額與 MissingPosition／RiskExceeded 由 owner 回答；klend 只算協議量與含證據計畫；刪 caller 重算與 alias；原風險與拒絕不變。
- Contract inputs: P01、P03、P06；I14c 的 repay 分離模式。
- Depends on: P01, P03, P06, I14c
- Files: P/klend/src/{position.rs,position_core.rs,position_risk.rs,position_borrow.rs,collateral.rs}；C/write-transaction/src/position_policy.rs；D/src/position.rs；P/klend/tests/{position_core,position_risk,position_borrow}；H/tests/{position_cases/borrow,position_replay}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Borrow 意圖／准入唯一 owner；不自動建倉、新借款標的與淨收額、風險拒絕原案例保留；無 caller 重算；原 position_borrow 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_core --test position_risk --test position_borrow && cargo test --locked --offline -p uniclaviger-host --test position_replay`
### I15a 精確准入政策搬遷至 write-transaction（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 放行市場／儲備／feed 的完整字面前綴、既有 Scope／stale／Farm 政策與准入判斷只由 C/write-transaction 的 position_policy／AssessPlan 回答；klend 只回證據與配置事實；刪 Host 預設 plan_position_input 回退、舊 plan_position、元件 plan_ready／plan_result 自填 ExecuteAllowed 路與純 delegate。
- Contract inputs: P01、P03、P06；I14d 的四動作契約。
- Depends on: P01, P03, P06, I14d
- Files: P/klend/src/{position_scope_policy.rs,position_farm.rs,position_farm/layout.rs,position_farm/metas.rs,collateral/refresh.rs}；C/write-transaction/src/{position_policy.rs,position_task.rs}；H/src/host/position.rs；C/write-transaction/tests/position_machine.rs；P/klend/tests/position_farm.rs；H/tests/{position_farm_capture,position_scope_wiring,position_scope_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 准入政策只有一個 owner；舊 plan_position／plan_position_input 回退與 plan_ready／plan_result 自填路徑刪除；放行市場／儲備／feed 完整字面條件原案例保留；T46 缺證據與裸輸入不可取得執行權，UnsupportedConfiguration 負例接到唯一輸入拒絕格，Pyth 正例仍通；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-klend --test position_farm && cargo test --locked --offline -p uniclaviger-host --test position_farm_capture --test position_scope_wiring --test position_scope_cli`
### I15b stale 准入政策與證據搬遷（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: stale 准入（obligation 與 target/non-target 單段 Scope 的個別刷新、當前輪 B 新價、非 Scope/Pyth stale 不納入、不得以舊價旗標填充）只由 write-transaction／klend 對應操作回答；刪相鄰重判與替代路徑；原 stale 只模擬／拒絕分支保留。
- Contract inputs: P01、P03、P06；I15a 的精確准入契約。
- Depends on: P01, P03, P06, I15a
- Files: P/klend/src/{position_scope_policy.rs,position_farm.rs,collateral/refresh.rs}；C/write-transaction/src/{position_policy.rs,position_task.rs}；H/src/host/position.rs；C/write-transaction/tests/position_machine.rs；P/klend/tests/position_farm.rs；H/tests/{position_farm_capture,position_scope_wiring,position_scope_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: stale 准入只有一處；原 stale 案例、舊價拒絕、無同 slot 回滾與 SimulationOnly 分支逐條保留；裸輸入與缺證據仍拒絕；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_farm && cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_farm_capture --test position_scope_cli`
### I15c Farm 證據與同步政策搬遷（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Farm V2 同步（target/non-target delegated collateral Farm、repay/borrow target debt farm 必須為空、無 Init、無獨立 Farm 或債務 Farm 放行）與 T24 回讀證據只由 klend／write-transaction 對應操作回答；刪重複 Farm 判斷與舊路徑；原對帳與拒絕分支不變。
- Contract inputs: P01、P03、P06；I15b 的 stale 契約。
- Depends on: P01, P03, P06, I15b
- Files: P/klend/src/{position_scope_policy.rs,position_farm.rs,position_farm/layout.rs,position_farm/metas.rs,collateral/refresh.rs}；C/write-transaction/src/{position_policy.rs,position_task.rs}；H/src/host/position.rs；C/write-transaction/tests/position_machine.rs；P/klend/tests/position_farm.rs；H/tests/{position_farm_capture,position_scope_wiring,position_scope_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Farm 證據與同步只有一處；V2 delegated collateral Farm 同步、debt farm 非空拒絕、無 Init 與獨立 Farm 拒絕逐條保留；T24 回讀驗證與差額拒絕不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_farm && cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_farm_capture --test position_scope_wiring`
### I16a solana-tx：倉位交易編譯操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: CompilePosition 一台機：v0／ALT 編譯、完整 envelope、唯一付款人／簽名者與程式允許集合、1,232 bytes 上限；刪重複 compile_task 與預設 context 委派；橋指令不得混入既有允許集合；原向量不變。
- Contract inputs: P01、P03、P06；I15c 的計畫契約。
- Depends on: P01, P03, P06, I15c
- Files: P/solana-tx/src/{task.rs,compile.rs,position.rs,codec.rs,decode.rs,sign.rs}；H/src/host/position.rs；P/klend/src/position_core.rs；P/solana-tx/tests/{position_codec,vectors,public_surface}；H/tests/{position_harness,position_replay}；P/klend/tests/position_core.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: CompilePosition 為唯一編譯入口，open 關閉；1,232 通過、1,233 拒絕；允許程式與 main-instruction 數不變；重複 compile_task 與預設 context 委派刪除；原 position_codec／vectors 期望值不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-tx --test position_codec --test vectors --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I16b tx-submit：blockhash 讀取操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ReadBlockhash 一台機（一次 Exchange）回答 Blockhash 或 ContextTooOld／ChainFailed；保留上下文下限與單次操作語意；刪重複預設 context 委派與 Host 猜測。
- Contract inputs: P01、P03、P06；I16a 的編譯輸入契約。
- Depends on: P01, P03, P06, I16a
- Files: P/tx-submit/src/{lib.rs,task.rs,rpc.rs,position.rs}；H/src/host/position.rs；P/klend/src/position_core.rs；P/tx-submit/tests/{position_rpc,public_surface}；H/tests/{position_harness,position_replay}；P/klend/tests/position_core.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: ReadBlockhash 為唯一入口；context floor、錯網與截斷失敗分類不變；取消預設 context 委派與 Host 錯誤猜測；原 position_rpc 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I16c tx-submit：費租估價操作機（QuoteFee、QuoteRent）（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: QuoteFee 與 QuoteRent 各一台機回答 Fee／Rent、ContextTooOld／PreflightRejected；保留 5,000 lamports 費限與 10,000,000 租限的原數值與使用位置；刪重複估價與 Host 猜測。
- Contract inputs: P01、P03、P06；I16b 的區塊上下文契約。
- Depends on: P01, P03, P06, I16b
- Files: P/tx-submit/src/{lib.rs,task.rs,rpc.rs,position.rs}；H/src/host/position.rs；P/klend/src/position_core.rs；P/tx-submit/tests/{position_rpc,public_surface}；H/tests/{position_harness,position_replay}；P/klend/tests/position_core.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 費與租各為單次操作機；租費數值與上限不變；錯誤分類與原斷言逐條保留；無重複估價；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I16d tx-submit：Simulate 模擬操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Simulate 一台機回答 Receipt 或 ChainFailed／ContextTooOld／ProgramRejected；完整交易（無 placeholder）模擬、單次送出與原失敗分類不變；刪重複模擬與 Host 猜測。
- Contract inputs: P01、P03、P06；I16c 的費租契約。
- Depends on: P01, P03, P06, I16c
- Files: P/tx-submit/src/{lib.rs,task.rs,rpc.rs,position.rs}；H/src/host/position.rs；P/klend/src/position_core.rs；P/tx-submit/tests/{position_rpc,public_surface}；H/tests/{position_harness,position_replay}；P/klend/tests/position_core.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: Simulate 為唯一模擬入口；完整 envelope（無 placeholder）與單次 simulateTransaction 不變；原 receipt 差值與失敗分類不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I16e tx-submit／klend：模擬回讀操作機（DescribePostAccounts、ValidateSimulation）（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 模擬後回讀需求與收據驗證由 klend 的 DescribePostAccounts／ValidateSimulation 操作回答；保留 T24 與 Farm 回讀、stake 差額與前後值核對；刪重複回讀與 Host 協議錯誤猜測。
- Contract inputs: P01、P03、P06；I16d 的模擬收據契約。
- Depends on: P01, P03, P06, I16d
- Files: P/klend/src/position_core.rs；P/solana-tx/src/{task.rs,position.rs,decode.rs}；P/tx-submit/src/{task.rs,position.rs}；P/klend/tests/position_core.rs；H/tests/{position_harness,position_replay}；P/solana-tx/tests/position_codec.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 回讀與收據驗證只有 klend 操作一處；T24／Farm 回讀與差額拒絕不變；Host 不再猜測協議錯誤；原 position_core／position_replay 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-klend --test position_core && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I16f solana-tx：本地驗簽操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 倉位交易本地驗簽與嚴格 verification（DecodeMessage、DecodeTransaction、VerifyFrozen）只由 solana-tx 對應操作回答；wrong public key／wrong bytes／wrong signature／額外簽名者全拒絕；不刪有獨立語意的輸入；原向量不變。
- Contract inputs: P01、P03、P06；I16e 的回讀契約。
- Depends on: P01, P03, P06, I16e
- Files: P/solana-tx/src/{task.rs,codec.rs,decode.rs,sign.rs,position.rs}；P/klend/src/position_core.rs；P/solana-tx/tests/{position_codec,vectors,public_surface}；P/klend/tests/position_core.rs；H/tests/{position_harness,position_replay}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 本地驗簽只有一入口；完整 envelope、上限、trailing bytes、短向量與簽名順序斷言逐條保留；錯簽不可產生可廣播交易；原 vectors／position_codec 期望值不改；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-tx --test position_codec --test vectors --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_harness --test position_replay`
### I17a write-transaction：確認欄位契約與 production_d1_b 授權來源（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 確認摘要涵蓋欄位、用途與授權綁定只由 write-transaction 的 position_digest／position_task 操作回答；保留 production_d1_b 正式授權來源與既有欄位順序；刪裸 digest 與外部可改判斷；只模擬不得製造可用確認。
- Contract inputs: P01、P03、P06；I16f 的驗簽契約。
- Depends on: P01, P03, P06, I16f
- Files: C/write-transaction/src/{position_digest.rs,position_policy.rs,position_task.rs,position_execution.rs}；H/src/host/tasks/authorization.rs；D/src/{write.rs,position.rs}；C/write-transaction/tests/{position_machine,public_surface}；H/tests/{position_modes,position_flow,position_execute}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 確認欄位與綁定只由 owner 一處；production_d1_b 授權來源保留；裸 digest 與重複 gates 刪除；只模擬不得產確認；原欄位變異向量（fixtures/transactions/position-{digest,wire,output}.json 唯讀）逐條通過；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_modes --test position_flow --test position_execute`
### I17b write-transaction：確認編碼與摘要域（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: position 確認 canonical 編碼、欄位順序、長度／數字編碼、可選值標記、nonce、時間與摘要大小寫只由 write-transaction 的 position_digest 唯一回答；域固定 kamino-write-confirmation/v2；刪重複編碼與外部可改判斷；固定向量原樣通過。
- Contract inputs: P01、P03、P06；I17a 的欄位契約。
- Depends on: P01, P03, P06, I17a
- Files: C/write-transaction/src/{position_digest.rs,position_task.rs,position_execution.rs}；D/src/{write.rs,position.rs}；C/write-transaction/tests/{position_machine,public_surface}；H/tests/{position_modes,position_flow}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 確認編碼只有一處；域、欄位順序、數值與摘要格式逐字不變；既有 position-digest／position-wire／position-output fixture 向量逐條保留；未授權零效果；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_modes --test position_flow`
### I17c write-transaction：執行授權時窗（TTL 300,000 ms）（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 執行授權時窗與有效期判斷（固定 300,000 ms、now ≥ expiresAt 過期、時鐘倒退拒絕、各入口原取時）只由授權操作回答；刪重複時間判斷；原 299999／300000 邊界與零效果案例保留。
- Contract inputs: P01、P03、P06；I17b 的摘要契約。
- Depends on: P01, P03, P06, I17b
- Files: C/write-transaction/src/{position_digest.rs,position_policy.rs,position_task.rs,position_execution.rs}；C/write-transaction/tests/{position_machine,public_surface}；H/tests/{position_modes,position_flow,position_execute}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 時窗判斷只有一處；299999 有效、300000 過期、now > expiresAt 與時鐘倒退拒絕；各入口取時點不變；過期零簽名零廣播；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_modes --test position_flow --test position_execute`
### I17d write-transaction：執行准入與一次授權（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ExecutePosition 的執行准入、Claim 一次授權、簽後不可回退與重規劃拒絕由對應 task machine 回答；刪重複 gates 與外部可改判斷；原重規劃、未授權、TTL 過期、一次 claim 與零效果案例逐條保留。
- Contract inputs: P01、P03、P06；I17c 的時窗契約。
- Depends on: P01, P03, P06, I17c
- Files: C/write-transaction/src/{position_policy.rs,position_task.rs,position_execution.rs}；H/src/host/tasks/authorization.rs；D/src/{write.rs,position.rs}；C/write-transaction/tests/position_machine.rs；H/tests/{position_modes,position_flow,position_execute}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 執行准入只有一個入口；裸 digest、重複 gates 與外部可改判斷刪除；重規劃與未授權零效果；原 position_machine／position_execute 斷言逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_modes --test position_flow --test position_execute`
### I18a store：position preview create 操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: CreatePositionPreview 一台機（Create→Created／Exists、RevisionConflict、IllegalTransition）：鎖內條件、不可改欄位與 position-previews/v2 命名空間不變；Host 只發一次效果；同片撤 run 通用替代寫路。
- Contract inputs: P01、P03、P06；I17d 的授權內容契約。
- Depends on: P01, P03, P06, I17d
- Files: P/store/src/preview.rs；H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/position_task.rs；P/store/tests/{preview_store,public_surface}；H/tests/{position_execute,position_flow}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: create 只有一台機一入口；目錄、權限、鎖、CAS、原子持久化與重開可讀不變；通用替代寫路刪除；原 preview_store 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test preview_store --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_execute --test position_flow`
### I18b store：position preview load 操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: LoadPositionPreview 一台機回答 Loaded／Missing／BadVersion／IllegalTransition；刪 map_load_record_error 對 expired／backwards／clock 的文字搜尋，改接原因結果；原損壞、版本不符、symlink 與重開案例不變。
- Contract inputs: P01、P03、P06；I18a 的 create 契約。
- Depends on: P01, P03, P06, I18a
- Files: P/store/src/preview.rs；H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/position_task.rs；P/store/tests/{preview_store,public_surface}；H/tests/{position_execute,position_flow}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: load 只有一台機；錯誤由 typed 原因決定，無 error.message 搜尋；損壞／版本／symlink／missing 原分支保留；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test preview_store && cargo test --locked --offline -p uniclaviger-host --test position_execute --test position_flow`
### I18c store：position preview claim 操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ClaimPositionPreview 一台機回答 Claimed／ExpiredAtClaim／RevisionConflict／IllegalTransition；刪 map_claim_error 文字搜尋，改接原因結果；跨程序 lock＋CAS 單次 claim 與併發只有一勝者不變。
- Contract inputs: P01、P03、P06；I18b 的 load 契約。
- Depends on: P01, P03, P06, I18b
- Files: P/store/src/preview.rs；H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/position_task.rs；P/store/tests/{preview_store,public_surface}；H/tests/{position_execute,position_flow}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: claim 只有一台機；過期、重複 claim、併發單勝者與 CAS 競爭不變；無文字搜尋；簽前 claim 失敗零簽名；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test preview_store && cargo test --locked --offline -p uniclaviger-host --test position_execute --test position_flow`
### I18d store：position preview 記簽名操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: RecordPositionSignature 一台機（CompareAppend→Recorded／RevisionConflict／IllegalTransition）；簽名一致性與簽後不可回退不變；保留簽後高度核對；刪重複決策與文字搜尋。
- Contract inputs: P01、P03、P06；I18c 的 claim 契約。
- Depends on: P01, P03, P06, I18c
- Files: P/store/src/preview.rs；H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/position_task.rs；P/store/tests/{preview_store,public_surface}；H/tests/{position_execute,position_flow}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 記簽名只有一台機；簽名一致性、記錄失敗、簽後過期與記錄後不可改欄位不變；簽後高度核對保留；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test preview_store && cargo test --locked --offline -p uniclaviger-host --test position_execute --test position_flow`
### I18e store：position preview 結案操作機（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ClosePositionPreview 一台機（CompareClose→Closed／RevisionConflict／IllegalTransition）；預覽結案與歷史保留不變；刪 run 通用替代寫路與重複決策；原結案、清理與簽後過期零送案例全保留。
- Contract inputs: P01、P03、P06；I18d 的記簽名契約。
- Depends on: P01, P03, P06, I18d
- Files: P/store/src/preview.rs；H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/position_task.rs；P/store/tests/{preview_store,public_surface}；H/tests/{position_execute,position_flow}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 結案只有一台機；預覽結案與清理次序、簽後過期零送、記錄失敗分支不變；原 store／position_execute／position_flow 斷言逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test preview_store --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_execute --test position_flow`
### I19a PositionDelivery：唯一送達判斷與追蹤表（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 唯一送達判斷歸 Host 的 PositionDelivery 表：Accepted、Duplicate、不確定送達、Processed 只查、Absent 且可重送才同 bytes 單發、矛盾簽名不得重送、Confirmed／Failed／Rejected／Unknown（保留簽名）；同片撤正式 signature_status 內迴圈、元件 resend_attempts、plugin resends 與獨立 resend port；原上限放 runtime，單次適配器只收已授權凍結物。
- Contract inputs: P01、P03、P06；I18e 的預覽／簽名契約。
- Depends on: P01, P03, P06, I18e
- Files: H/src/host/{position.rs,tasks.rs,tasks/execution.rs}；C/write-transaction/src/{position_task.rs,position_execution.rs}；P/tx-submit/src/position.rs；H/tests/position_tracking.rs；C/write-transaction/tests/position_machine.rs；P/tx-submit/tests/position_rpc.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 送達判斷只有 PositionDelivery 表一處；原 0／1／2 次、第三次拒絕、異 bytes 零請求、Processed 不重送、矛盾簽名案例移到實際預算 owner 驅動後仍通過；單次 wire 斷言仍在 plugin；正式內迴圈與重複 resend 程式碼刪除；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc && cargo test --locked --offline -p uniclaviger-host --test position_tracking`
### I19b PositionDelivery：簽前重建預算搬遷（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 簽前最多兩次重建的預算與元件事件（不能新增正式重建路徑）按 I19a 同法收斂至 Host runtime 表，元件不再持有重試計數；原上限可縮小、簽前重建事件與零簽名分支不變。
- Contract inputs: P01、P03、P06；I19a 的 PositionDelivery 表。
- Depends on: P01, P03, P06, I19a
- Files: H/src/host/{position.rs,tasks/execution.rs}；C/write-transaction/src/{position_task.rs,position_execution.rs}；P/tx-submit/src/position.rs；H/tests/{position_tracking,position_execute}；C/write-transaction/tests/position_machine.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 重建計數只存在 runtime；正式重建路徑不多於原兩次且可縮小；原簽前重建事件與拒絕案例不變；元件無 resend／rebuild 計數欄位；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction --test position_machine && cargo test --locked --offline -p uniclaviger-host --test position_tracking --test position_execute`
### I20a 清除已停用 v1 TTY 確認途徑（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 刪除已停用 v1 TTY 確認的可執行舊路與相關 runner 分支；仍有獨立業務斷言的歷史驗證收為唯一私有規則或獨立歷史輸入機，不可執行；不恢復舊 --confirm-digest／TTY／--yes 繞過；共用值與仍有效 signer v1 不刪。
- Contract inputs: P01、P03、P06；I02b 的文法拒絕契約。
- Depends on: P01, P03, P06, I19b
- Files: C/write-transaction/src/{intent.rs,execute.rs,digest.rs,write_task.rs,lib.rs}；P/terminal/src/{input.rs,render/write.rs,task.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs}；D/src/write.rs；C/write-transaction/src/tests.rs；P/terminal/tests/write_projection.rs；H/tests/{legacy_write_lock,write_acceptance,write_wiring,write_boundaries}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 舊 v1 TTY 確認路不可達且來源刪除；歷史驗證仍有原斷言；不以刪測試解決；舊 write_acceptance／write_wiring／legacy_write_lock／write_boundaries 原向量、拒絕與無 I/O 全保留；public_surface 更新；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction && cargo test --locked --offline -p uniclaviger-terminal --test write_projection && cargo test --locked --offline -p uniclaviger-host --test legacy_write_lock --test write_acceptance --test write_wiring --test write_boundaries`
### I20b 清除舊 intent 執行路徑（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 刪除舊 intent 執行入口與 write_task 的舊執行方法；舊路徑不可執行；仍有獨立斷言的舊格式驗證保留為私有歷史輸入；新路徑權限唯一持有；原寫入拒絕與零效果向量不變。
- Contract inputs: P01、P03、P06；I20a 的清除後狀態。
- Depends on: P01, P03, P06, I20a
- Files: C/write-transaction/src/{intent.rs,execute.rs,write_task.rs,lib.rs}；P/terminal/src/{input.rs,task.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs}；D/src/write.rs；C/write-transaction/src/tests.rs；H/tests/{legacy_write_lock,write_acceptance,write_wiring,write_boundaries}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 舊 intent 執行入口與方法刪除；歷史驗證不可執行；write_acceptance／write_wiring／legacy_write_lock 原斷言全綠；無第二入口；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-write-transaction && cargo test --locked --offline -p uniclaviger-host --test legacy_write_lock --test write_acceptance --test write_wiring --test write_boundaries`
### I20c 清除舊 preview 投影與 v1 輸出殘留（R1, R3, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 刪除舊預覽投影與 v1 相關 render 路徑；terminal 只保留現役輸出入口；write_projection 原向量與拒絕不變；不刪 signer v1 或 legacy 交易解碼等仍有效功能。
- Contract inputs: P01、P03、P06；I20b 的清除後狀態。
- Depends on: P01, P03, P06, I20b
- Files: P/terminal/src/{input.rs,render/write.rs,task.rs,lib.rs}；C/write-transaction/src/{digest.rs,write_task.rs,lib.rs}；H/src/host/{mod.rs,tasks.rs}；D/src/write.rs；C/write-transaction/src/tests.rs；P/terminal/tests/{write_projection,public_surface}；H/tests/{legacy_write_lock,write_acceptance,write_wiring}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R10
- Done when: 舊預覽投影入口刪除；write_projection 原向量與文字／JSON 斷言保留；仍有效 legacy 解碼與 signer v1 不刪；public_surface 更新；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test write_projection --test public_surface && cargo test --locked --offline -p uniclaviger-host --test legacy_write_lock --test write_acceptance --test write_wiring`
### I20d 清除 runner 空方法與失責 module／Cargo 邊（R1, R3, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 刪除 runner 空方法、只轉發的失責方法與不再有責任的 module／Cargo 邊；保留 Host 分離的 binding、preview、record、signer 與廣播能力；結構斷言更新為同等嚴格的新實體與數量，不放寬。
- Contract inputs: P01、P03、P06；I20c 的清除後狀態。
- Depends on: P01, P03, P06, I20c
- Files: C/write-transaction/src/{lib.rs,write_task.rs,execute.rs}；P/terminal/src/lib.rs；H/src/host/{mod.rs,tasks.rs}；H/Cargo.toml；C/write-transaction/tests/public_surface.rs；H/tests/{write_boundaries,boundaries,public_surface}；各 crate AGENTS/maps；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R3, R6, R7, R8, R9, R10
- Done when: runner 空方法與失責 module／Cargo 邊刪除；workspace 編譯綠；結構斷言更新且同等嚴格；原 write_boundaries／boundaries／public_surface 斷言全綠；不新增 crate；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test write_boundaries --test boundaries --test public_surface && cargo check --locked --offline --workspace --all-targets`
### I21a signer-client：v1 sign frame、請求綁定與回應（R1, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: v1 sign frame 編解碼、請求綁定與回應核對只由 signer-client 的 PrepareRequest／DecodeRequest／EncodeReply／ValidateReply 操作回答；刪裸 prepare_sign_request、重複 identity／slot 映射與僅轉傳的 SignerClientPort 路；v1 交互、錯 request 與缺槽不變。
- Contract inputs: P01、P05、P06；I04d 的 handle 契約；既有 P/signer-client 與 H/h bridge。
- Depends on: P01, P05, P06, I20d
- Files: P/signer-client/src/{client.rs,protocol.rs,lib.rs}；H/src/host/{bridge.rs,tasks/execution.rs}；P/signer-client/tests/{signer_client,public_surface}；H/tests/{bridge_signer_socket,signer_boundary_audit,write_boundaries}；S/tests/e2e.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R5, R6, R7, R8, R10
- Done when: v1 sign codec／綁定只有 signer-client 一入口；裸 prepare_sign_request 與重複映射刪除；v1 交互、錯 request、缺槽與回應斷線不重簽不變；CLI 無 control 形狀；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-signer-client --test signer_client --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_signer_socket --test signer_boundary_audit --test write_boundaries && cargo test --locked --offline -p uniclaviger-host-signer --test e2e`
### I21b signer-client：v2 sign frame、槽映射與 signer 正式依賴邊（R1, R5, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: v2 sign frame、slot／expected identity／capability 綁定與回應只由 signer-client 對應操作回答；S Cargo.toml 將 signer-client 的無控制權 sign codec 從 dev 使用改為正式依賴，S 僅取 sign codec，control 永不進 CLI；刪重複 identity／slot 映射與 SignerClientPort 轉傳路。
- Contract inputs: P01、P05、P06；I21a 的 v1 契約。
- Depends on: P01, P05, P06, I21a
- Files: P/signer-client/src/{client.rs,protocol.rs,lib.rs}；S/Cargo.toml；S/src/server.rs；H/src/host/{bridge.rs,bridge_write.rs,tasks/execution.rs}；P/signer-client/tests/{signer_client,public_surface}；S/tests/e2e.rs；H/tests/{bridge_signer_socket,signer_boundary_audit,write_boundaries}；Cargo.lock；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R5, R6, R7, R8, R9, R10
- Done when: v2 frame／槽映射只有 signer-client 一入口；S 正式依賴 sign 路徑但 control 永不進 CLI（compile_fail／邊界測試）；v1/v2 交互、錯 request 與缺槽斷言全綠；Cargo.lock 更新且離線檢查綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-signer-client --test signer_client --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_signer_socket --test signer_boundary_audit --test write_boundaries && cargo test --locked --offline -p uniclaviger-host-signer --test e2e && cargo check --locked --offline --workspace --all-targets`
### I22a Signer Host：啟動與資源棧操作機（R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Signer serve 啟動流程（ValidateConfig→Harden/Probe→受保護 sockets→Serve）與初始化次序、資源逆序釋放只由對應操作機回答；刪 pub fn→*_task→raw key method 多重入口與重算鎖態；引入 write-transaction 內純簽名授權功能；保留服務資源棧。
- Contract inputs: P01、P05、P06；I21b 的 sign codec；既有 S/src 與 P/openssl-signer 契約。
- Depends on: P01, P05, P06, I21b
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs,control.rs}；C/write-transaction/src/{lib.rs,authorization.rs（純簽名授權操作）}；S/tests/{engine,e2e,keychain_unlock}；P/openssl-signer/tests/{key_store,evm_key}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R5, R6, R7, R8, R10
- Done when: 啟動只有唯一 runtime 入口與操作機；初始化次序、雙向隔離、權限、冷卻與檔變／SIGTERM 原案例保留；多重入口刪除；引入的授權功能只見公開身分／用途／請求摘要，不見私鑰、不開 socket；原 S 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e --test keychain_unlock && cargo test --locked --offline -p uniclaviger-openssl-signer --test key_store --test evm_key`
### I22b Signer Host：解鎖操作機（R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: unlock 從 /dev/tty 或繼承 fd 取 passphrase → 控制請求 → 核檔及身分 → 安裝或拒絕；失敗達 5 次／30 s 冷卻由 runtime 發冷卻有效事件；unlock 只有對應操作機；刪多重入口、重算鎖態與 control 直接繞路；v1 預設單槽、v2 明示槽不變。
- Contract inputs: P01、P05、P06；I22a 的啟動契約。
- Depends on: P01, P05, P06, I22a
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs,control.rs}；C/write-transaction/src/{lib.rs,authorization.rs}；S/tests/{engine,e2e,keychain_unlock}；P/openssl-signer/tests/key_store.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R5, R6, R7, R8, R10
- Done when: unlock 只有唯一入口；tty／fd、核檔、owner、0600、non-symlink、身分不符拒絕、冷卻 5 次／30 s 與 passphrase zeroize 不變；失敗不自動重試；原 keychain_unlock／engine／e2e 佔位對應測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e --test keychain_unlock && cargo test --locked --offline -p uniclaviger-openssl-signer --test key_store`
### I22c Signer Host：鎖定操作機（R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: lock 清該槽並更新狀態；idle 300 s、明確 lock、SIGTERM／SIGINT 與 key 檔 inode/mtime/size 變動觸發鎖定只依現有規則；刪重算鎖態與多重入口；原 v1／v2 槽隔離不變。
- Contract inputs: P01、P05、P06；I22b 的解鎖契約。
- Depends on: P01, P05, P06, I22b
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs}；S/tests/{engine,e2e}; P/openssl-signer/tests/key_store.rs；H/tests/{signer_boundary_audit,write_boundaries}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R5, R6, R7, R8, R10
- Done when: lock 只有唯一入口；idle／信號／檔變鎖定、槽隔離、金鑰清理與稽核時序不變；失敗不自動重試；原 engine／e2e 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e && cargo test --locked --offline -p uniclaviger-openssl-signer --test key_store && cargo test --locked --offline -p uniclaviger-host --test signer_boundary_audit --test write_boundaries`
### I22d Signer Host：狀態查詢操作機（R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: status 只回公開身分與狀態；缺槽、未支援 provider 停止；v1 預設單槽、v2 明示槽；刪重算鎖態與重複映射；status 不可取得秘密、不可簽名。
- Contract inputs: P01、P05、P06；I22c 的鎖定契約。
- Depends on: P01, P05, P06, I22c
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,control.rs}；S/tests/{engine,e2e}; H/tests/signer_boundary_audit.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R5, R6, R7, R8, R10
- Done when: status 只有唯一入口；公開欄位、缺槽與未支援 provider 原錯誤不變；不洩露秘密、不觸發簽名；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e && cargo test --locked --offline -p uniclaviger-host --test signer_boundary_audit`
### I22e Signer Host：簽名操作機與通道驗證（R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: v1 GetIdentity／SignMessage、v2 per-slot GetIdentity／SignMessage 各機：依通道、請求版本、slot、expected identity、精確內容驗證→槽可用授權→一次 provider call→回應／稽核；拒絕或回覆斷線不自行重簽；刪 raw key method 與重複入口。
- Contract inputs: P01、P05、P06；I22d 的狀態契約；write-transaction 內純簽名授權功能。
- Depends on: P01, P05, P06, I22d
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs}；P/signer-client/src/{client.rs,protocol.rs}；C/write-transaction/src/{lib.rs,authorization.rs}；S/tests/{engine,e2e,event_account}；P/openssl-signer/tests/{key_store,evm_key}；H/tests/{bridge_signer_socket,signer_boundary_audit}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R5, R6, R7, R8, R10
- Done when: 簽名各操作有獨立機且只有一入口；雙槽隔離、精確 digest、用途、身分、一次 provider call、拒絕與斷線不重簽、mlock／zeroize、稽核不留秘密或完整已簽交易不變；原 engine／e2e／key_store／evm_key 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test engine --test e2e --test event_account && cargo test --locked --offline -p uniclaviger-openssl-signer --test key_store --test evm_key && cargo test --locked --offline -p uniclaviger-host --test bridge_signer_socket --test signer_boundary_audit`
### I23a Signer Host：event 配置操作機（AllocateEvent）（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: AllocateEvent 核主槽與用途後配置一次性 in-memory Ed25519 event-account capability；生命周期只在 Signer Host；event 只限該筆 Solana burn、300,000 ms，不是常駐槽；去掉公開金鑰物件操作與 CLI 端能力狀態副本；原配置不等於簽名、錯用途與缺槽拒絕不變。
- Contract inputs: P01、P05、P06；I22e 的簽名／槽契約。
- Depends on: P01, P05, P06, I22e
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs}；P/signer-client/src/client.rs；H/src/host/bridge_write.rs；S/tests/{event_account,engine,e2e}；P/openssl-signer/tests/event_account.rs；H/tests/{bridge_execute,bridge_signer_socket}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: AllocateEvent 成獨立機且唯一入口；event 金鑰不進 Host／store／preview／audit；只綁該 transfer／burn 步／Solana chain／公鑰／handle／300,000 ms；配置不等於簽名；CLI 端無能力狀態副本；原 event_account／bridge_execute 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test event_account --test engine --test e2e && cargo test --locked --offline -p uniclaviger-openssl-signer --test event_account && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_signer_socket`
### I23b Signer Host：event 簽用操作機（SignEvent）（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: SignEvent 核 handle 與完整綁定後單次簽用；已用、過期、錯轉移一律無新簽名；使用後擦除與非敏感稽核依原時序；event 不升格為常駐槽；刪重複綁定判斷與 CLI 能力狀態。
- Contract inputs: P01、P05、P06；I23a 的配置契約。
- Depends on: P01, P05, P06, I23a
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs}；P/signer-client/src/client.rs；H/src/host/bridge_write.rs；S/tests/{event_account,engine}；P/openssl-signer/tests/event_account.rs；H/tests/{bridge_execute,bridge_signer_socket}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: SignEvent 成獨立機且唯一入口；錯用途、過期、使用後擦除、未知與確拒的處置差異逐條保留；已用／過期／錯轉移零新簽名；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test event_account --test engine && cargo test --locked --offline -p uniclaviger-openssl-signer --test event_account && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_signer_socket`
### I23c Signer Host：event 撤銷與到期清理操作機（RetireEvent）（R1, R4, R5, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: RetireEvent 撤銷、到期或服務結束時按原規則清除 capability 與資源；不知道送達不當明確失敗；刪 CLI 端能力狀態副本與公開金鑰物件操作；event 租不回收，維持顯示與指引。
- Contract inputs: P01、P05、P06；I23b 的簽用契約。
- Depends on: P01, P05, P06, I23b
- Files: S/src/{main.rs,server.rs,host_internal.rs,lib.rs,engine.rs}；P/openssl-signer/src/{lib.rs,task.rs,key_store.rs}；P/signer-client/src/client.rs；H/src/host/{bridge_write.rs,bridge_read.rs}；S/tests/{event_account,engine,e2e}；P/openssl-signer/tests/event_account.rs；H/tests/{bridge_execute,bridge_signer_socket}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R5, R6, R7, R8, R10
- Done when: RetireEvent 成獨立機且唯一入口；撤銷、到期、服務結束清除時序、未知送達處理與不回收租不變；CLI 無能力狀態副本；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer --test event_account --test engine --test e2e && cargo test --locked --offline -p uniclaviger-openssl-signer --test event_account && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_signer_socket`
### I24a bridge-transfer：路線（ListRoutes）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 四條雙向 native USDC 路線與產品放行方向只由 C/bridge-transfer 的 ListRoutes 操作回答；P/cctp 提供協議常數但無第二份業務路由表；刪 validate_quote／validate_fee_bound／check_measured_fee／validate_preview_time 裸 re-export 及資料建構內政策；原路線與拒絕不變。
- Contract inputs: P01、P04、P06；I23c 的 signer 契約。
- Depends on: P01, P04, P06, I23c
- Files: D/src/bridge.rs；C/bridge-transfer/src/{policy.rs,lib.rs}；P/cctp/src/{constants.rs,quote.rs,task.rs,lib.rs}；H/src/host/bridge_read.rs；D/tests/bridge_data.rs；C/bridge-transfer/tests/bridge_machine.rs；P/cctp/tests/cctp_quote.rs；H/tests/{bridge_flow,bridge_modes}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 路線政策只有 bridge-transfer 一處；四路雙向、資產放行與不支援路線拒絕逐條保留；裸 re-export 與資料建構內政策刪除；原 cctp_quote／bridge_flow／bridge_modes 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-cctp --test cctp_quote && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_modes`
### I24b bridge-transfer：金額與費限（CheckProtocolAmount）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 0 < amount ≤ 10,000,000、最多六位小數、fee bound < amount、扣款上限、最低實收與費限拒絕由 bridge-transfer 的 CheckProtocolAmount 操作回答；cctp 只提供協議量與費率；刪裸 validate 函式 re-export 與資料建構內政策。
- Contract inputs: P01、P04、P06；I24a 的路線契約。
- Depends on: P01, P04, P06, I24a
- Files: D/src/bridge.rs；C/bridge-transfer/src/{policy.rs,lib.rs}；P/cctp/src/{constants.rs,quote.rs,task.rs}；H/src/host/bridge_read.rs；C/bridge-transfer/tests/bridge_machine.rs；P/cctp/tests/cctp_quote.rs；H/tests/{bridge_flow,bridge_modes,bridge_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 金額與費限政策只有一處；0、負、超精度、>10M、fee bound 等於或大於 amount、超上限與 CapacityInsufficient 原案例逐條保留；無裸 re-export；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-cctp --test cctp_quote && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_modes --test bridge_cli`
### I24c bridge-transfer：報價與成本（QuoteTransfer）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: QuoteTransfer（Terms→Costs）回答 Quote、WithUnknownCosts／InvalidAmount、FeeExceeded、CapacityInsufficient；Standard/Fast 模式、標準費、Fast 額度不足拒絕、未知成本不填零只由 owner 回答；cctp 只算協議條款與成本；刪重複政策與裸 re-export。
- Contract inputs: P01、P04、P06；I24b 的金額契約。
- Depends on: P01, P04, P06, I24b
- Files: C/bridge-transfer/src/{policy.rs,lib.rs,task.rs}；P/cctp/src/{constants.rs,quote.rs,task.rs,lib.rs}；H/src/host/bridge_read.rs；C/bridge-transfer/tests/bridge_machine.rs；P/cctp/tests/cctp_quote.rs；H/tests/{bridge_flow,bridge_modes,bridge_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Quote 政策只有 bridge-transfer 一處；預設 Standard／明示 Fast、未知成本原因、Fast 額度不足與費用上限原斷言保留；cctp 無第二份業務路由表或政策；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-cctp --test cctp_quote && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_modes`
### I24d bridge-transfer：前置核對與 prepare（PrepareTransfer）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: PrepareTransfer（Recipient→Quote→(Allowance)）回答 Ready、ApprovalNeeded、Gaps／MissingRecipient、InvalidQuote；前置條件與已知缺項不把未知當零；prepare 只回報缺項、無 approve 效果；無 ATA 拒絕；刪重複 validate_quote／validate_fee_bound／check_measured_fee／validate_preview_time 裸 re-export。
- Contract inputs: P01、P04、P06；I24c 的報價契約。
- Depends on: P01, P04, P06, I24c
- Files: C/bridge-transfer/src/{policy.rs,lib.rs,task.rs}；P/cctp/src/{constants.rs,quote.rs,task.rs,lib.rs}；P/evm/src/{usdc.rs,allowance.rs}；P/solana-cctp/src/ata.rs；H/src/host/{bridge_read.rs,bridge.rs}；C/bridge-transfer/tests/bridge_machine.rs；P/cctp/tests/cctp_quote.rs；H/tests/{bridge_flow,bridge_modes,bridge_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: prepare 只由 bridge-transfer 操作回答且無效果；缺收款人、缺 ATA、未知成本與精確 approve 建議原案例保留；裸 re-export 與政策重複刪除；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-cctp --test cctp_quote && cargo test --locked --offline -p uniclaviger-host --test bridge_flow --test bridge_modes --test bridge_cli`
### I25a evm：allowance 觀察與 approve 決策（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: EVM allowance 讀取與 DecideApproval（Skip／ExactAmount、UnsupportedSource、WrongSpender）只由 evm 對應操作回答；足額跳過只由 DecideApproval 判；approve 僅本次所需額度、不無限授權、不自動 revoke；刪裸 codec／parse_receipt 匯出與 Host 重判。
- Contract inputs: P01、P04、P06；I24d 的 prepare 契約。
- Depends on: P01, P04, P06, I24d
- Files: P/evm/src/{allowance.rs,usdc.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs,bridge.rs}；P/evm/tests/{evm_allowance,public_surface}；H/tests/{bridge_execute,bridge_reconcile,bridge_submit_diagnostics}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: allowance 觀察與 approve 決策只有 evm 適配一處；錯 spender、不足只准精確額度、足額跳過、非 EVM 來源拒絕、不無限授權與不自動 revoke 原案例保留；原 evm_allowance／bridge_execute 斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_allowance --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_reconcile`
### I25b evm：費價、nonce 與 gas 上限（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: EVM ReadNonce、ReadFeeQuote、EstimateGas 與 VerifyNetwork 各機回答 Nonce／Fee／Estimate／Network 或錯鏈／限流／拒絕；gas headroom 與 fee bound 判斷保留；刪重複費價判斷與 Hand 猜測；原錯網與費上限斷言不變。
- Contract inputs: P01、P04、P06；I25a 的 allowance 契約。
- Depends on: P01, P04, P06, I25a
- Files: P/evm/src/{nonce_gas.rs,profile.rs,endpoint.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs,bridge.rs}；P/evm/tests/{evm_profile,evm_endpoint,evm_codec}；H/tests/{bridge_endpoint,bridge_execute,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 非 EVM 讀取各為單次操作機；chain id、gas headroom、fee bound、限流與拒絕分支不變；無 Host 費價判斷；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_profile --test evm_endpoint --test evm_codec && cargo test --locked --offline -p uniclaviger-host --test bridge_endpoint --test bridge_execute --test bridge_fault`
### I25c evm：ABI 與 calldata 建構（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: EVM ABI 選擇子、BuildApproval／BuildBurn／BuildReceive 與 ValidateAsset／ValidateSpender 只由 evm 操作回答；錯 token、forbidden call、錯 spender 切拒絕；刪 Host decode_abi_bytes 與裸 codec 匯出；原編碼向量不變。
- Contract inputs: P01、P04、P06；I25b 的費價契約。
- Depends on: P01, P04, P06, I25b
- Files: P/evm/src/{calldata.rs,usdc.rs,encode.rs,event.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/evm/tests/{evm_codec,evm_receipt,public_surface}；H/tests/{bridge_execute,bridge_submit_diagnostics}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: ABI／calldata 只有 evm 一處；USDC.e／假 USDC、forbidden call、錯 spender、固定選擇子與向量逐條保留；Host 不再手拆 ABI 或持有裸 codec；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_codec --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_submit_diagnostics`
### I25d evm：交易編碼與解碼（EncodeTransaction／DecodeTransaction）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: EIP-1559 交易編碼、解碼與 VerifyAndFreeze 只由 evm 對應操作回答；兩個不可變網路 profile（Ethereum Mainnet／Arbitrum One）不可互換；欄位與簽名格式不變；刪裸 codec／parse_receipt 匯出與 Host 手寫編解碼。
- Contract inputs: P01、P04、P06；I25c 的 ABI 契約。
- Depends on: P01, P04, P06, I25c
- Files: P/evm/src/{encode.rs,calldata.rs,profile.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/evm/tests/{evm_codec,evm_profile,public_surface}；H/tests/{bridge_execute,bridge_submit_diagnostics}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: EVM 交易編解碼只有一處；兩 profile 不串線、驗簽與凍結原語意保留；Host 不再手寫 codec；原 evm_codec／evm_profile 向量不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_codec --test evm_profile && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_submit_diagnostics`
### I25e evm：事件抽取與收據驗證（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ExtractDeposit／ExtractBurn／ExtractReceive 與收據驗證只由 evm 對應操作回答；事件與收據失敗分類（WrongNetwork、EventMismatch、NotFount／Reverted 等原分支）保留；刪 Host 手拆 receipt JSON 與重複驗證；原 evm_receipt 向量不變。
- Contract inputs: P01、P04、P06；I25d 的交易契約。
- Depends on: P01, P04, P06, I25d
- Files: P/evm/src/{receipt.rs,event.rs,encode.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/evm/tests/{evm_receipt,evm_codec,public_surface}；H/tests/{bridge_reconcile,bridge_execute,bridge_submit_diagnostics}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 事件抽取與收據驗證只有 evm 一處；原 receipt／event 向量、錯網與 reverted 分支逐條保留；Host 無手拆 JSON；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_receipt --test evm_codec && cargo test --locked --offline -p uniclaviger-host --test bridge_reconcile --test bridge_execute --test bridge_submit_diagnostics`
### I25f evm：本地驗簽與凍結（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: EVM 本地簽名驗證、VerifyAndFreeze 與簽名角色核對只由 evm 對應操作回答；錯簽、錯鏈、錯交易內容不可產生可廣播凍結物；刪 Host 手寫驗簽實作所在入口與裸 __ 匯出；原錯簽與拒收斷言不變。
- Contract inputs: P01、P04、P06；I25e 的事件契約。
- Depends on: P01, P04, P06, I25e
- Files: P/evm/src/{event.rs,encode.rs,receipt.rs,task.rs,lib.rs}；H/src/host/{bridge_write.rs,bridge.rs}；P/evm/tests/{evm_codec,evm_receipt,public_surface}；H/tests/{bridge_execute,bridge_submit_diagnostics,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: EVM 本地驗簽與凍結只有 evm 一處；錯簽、錯內容、錯鏈與拒收原案例逐條保留；Host 無手寫驗簽；零廣播斷言維持；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-evm --test evm_codec --test evm_receipt && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_submit_diagnostics --test bridge_fault`
### I26a solana-cctp：收款 ATA 檢查操作機（ResolveRecipient）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Solana 收款 ATA 存在與 owner／mint 檢查、ResolveRecipient 只由 solana-cctp 對應操作回答；無 ATA 即拒絕、不代建、不代付；刪 Host 手拆 ATA 與重複檢查；原 ATA 向量不變。
- Contract inputs: P01、P04、P06；I25f 的 EVM 凍結契約。
- Depends on: P01, P04, P06, I25f
- Files: P/solana-cctp/src/{ata.rs,program.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/solana-cctp/tests/{solana_cctp_ata,public_surface}；H/tests/{bridge_simulate_fixtures,bridge_execute}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 收款帳戶與 ATA 檢查只有 solana-cctp 一處；缺 ATA、錯 mint／owner 拒絕、無代建代付、原 ATA 向量逐條保留；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp --test solana_cctp_ata --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_simulate_fixtures --test bridge_execute`
### I26b solana-cctp：事件抽取與事件帳戶檢查（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ExtractSent／ExtractReceived、CheckEventAccount 與事件模板只由 solana-cctp 對應操作回答；程式與事件位置歸鏈適配；刪 Host 重複模板核對與手拆 JSON；原 event／event_account 向量不變。
- Contract inputs: P01、P04、P06；I26a 的收款契約。
- Depends on: P01, P04, P06, I26a
- Files: P/solana-cctp/src/{event.rs,message.rs,program.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/solana-cctp/tests/{solana_cctp_event,solana_cctp_event_account,public_surface}；H/tests/{bridge_simulate_fixtures,bridge_execute,bridge_reconcile}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Solana CCTP 事件抽取與 event-account 檢查只有一處；程式位置、模板與錯事件拒絕原向量保留；Host 不再重複比對；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp --test solana_cctp_event --test solana_cctp_event_account && cargo test --locked --offline -p uniclaviger-host --test bridge_simulate_fixtures --test bridge_execute --test bridge_reconcile`
### I26c solana-cctp：費租檢查（AssessFees）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: AssessFees 與最小 rent／fee 檢查只由 solana-cctp 對應操作回答；原費租上限與未知成本不填零保留；刪 Host 重複費租判斷與 plugin 政策混合；原 fee 與 simulate fixtures 測試不變。
- Contract inputs: P01、P04、P06；I26b 的事件契約。
- Depends on: P01, P04, P06, I26b
- Files: P/solana-cctp/src/{fee.rs,message.rs,task.rs,lib.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/solana-cctp/tests/{solana_cctp_codec,solana_cctp_instruction,public_surface}；H/tests/bridge_simulate_fixtures.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Solana 費租計算只有 solana-cctp 一處；費租數值與上限、缺帳戶租拒絕、未知不填零逐條保留；原 simulate fixtures 斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp --test solana_cctp_codec --test solana_cctp_instruction --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_simulate_fixtures`
### I26d solana-cctp：burn／receive 指令組裝（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: PlanBurn、PlanReceive、Compile、AssembleBurn、AssembleReceive 只由 solana-cctp 對應操作回答；雙簽 placeholder／程式拒絕／0 廣播與完整 envelope 不變；刪 Host 重複指令組裝；橋指令不混入 solana-tx 倉位允許集合。
- Contract inputs: P01、P04、P06；I26c 的費租契約。
- Depends on: P01, P04, P06, I26c
- Files: P/solana-cctp/src/{instruction.rs,message.rs,program.rs,task.rs,lib.rs}；P/solana-tx/src/{compile.rs,lib.rs}；H/src/host/{bridge_write.rs,bridge_read.rs}；P/solana-cctp/tests/{solana_cctp_instruction,solana_cctp_codec}；H/tests/{bridge_simulate_fixtures,bridge_execute}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Solana CCTP 指令組裝只有一處；雙簽 placeholder、程式拒絕與零廣播原案例保留；solana-tx 允許集合未被橋指令污染；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp --test solana_cctp_instruction --test solana_cctp_codec && cargo test --locked --offline -p uniclaviger-host --test bridge_simulate_fixtures --test bridge_execute`
### I26e solana-cctp：訊息解碼、驗簽與凍結（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ParseMessage、VerifySignature、VerifyFrozen 與 legacy 訊息解析只由 solana-cctp 對應操作回答；本地 Ed25519 對 frozen bytes 驗簽、錯簽／錯 envelope 拒絕；刪 Host 手寫驗簽與重複解析；雙簽順序與原向量不變。
- Contract inputs: P01、P04、P06；I26d 的指令契約。
- Depends on: P01, P04, P06, I26d
- Files: P/solana-cctp/src/{message.rs,event.rs,instruction.rs,program.rs,task.rs,lib.rs}；P/rpc/src/exchange.rs；H/src/host/{bridge_write.rs,bridge_read.rs}；P/solana-cctp/tests/{solana_cctp_codec,solana_cctp_instruction,solana_cctp_event}；H/tests/{bridge_execute,bridge_submit_diagnostics}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Solana 訊息解析與本地驗簽只有一處；雙簽順序、legacy 訊息、錯簽與錯 envelope 拒絕逐條保留；getTransaction 封包歸 rpc；Host 無手寫驗簽；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp --test solana_cctp_codec --test solana_cctp_instruction --test solana_cctp_event && cargo test --locked --offline -p uniclaviger-rpc --test exchange && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_submit_diagnostics`
### I27a cctp：Iris 查詢、等待與證明分類（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: Iris ResolveEndpoint／ReadFees／ReadFastAllowance／ReadAttestation 各機回答 Evidence、Pending、Expired、RateLimited、HttpError、NonJson、ShapeMismatch、TransportError；預設等待 300,000 ms／5 s、步狀態 3 次／500 ms 只屬 runtime，不入 machine state；撤兩套等待決策；原 Iris capture／transport 斷言不變。
- Contract inputs: P01、P04、P06；I26e 的訊息契約。
- Depends on: P01, P04, P06, I26e
- Files: P/cctp/src/{iris.rs,message.rs,task.rs}；H/src/host/{bridge.rs,bridge_read.rs,bridge_write.rs}；P/cctp/tests/{iris_attestation,iris_http_transport}；H/tests/{bridge_iris_capture,bridge_reconcile,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: Iris 讀取與等待只有一處；兩套等待決策刪除；300,000 ms／5 s、3 次／500 ms 各自獨立於授權 TTL；403、非 JSON、pending、Fast 到期、限流、transport 分類與 diagnostics 原案例保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-cctp --test iris_attestation --test iris_http_transport && cargo test --locked --offline -p uniclaviger-host --test bridge_iris_capture --test bridge_reconcile --test bridge_fault`
### I27b cctp：訊息綁定與 canonical attestedMessageId（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: BindMessage、VerifyProof 與模板核對只由 cctp 協議操作回答；模板與原筆事實相符才採用 canonical attestedMessageId 並保留原頂層識別；撤重複 verify_*_attested_template、record_verified_expected 及散落 effective_message_id；產品關聯歸 ResolveEvidence；原替換證明拒絕與 canonical 斷言不變。
- Contract inputs: P01、P04、P06；I27a 的 Iris 契約。
- Depends on: P01, P04, P06, I27a
- Files: P/cctp/src/{message.rs,iris.rs,task.rs}；C/bridge-transfer/src/status.rs；H/src/host/{bridge.rs,bridge_read.rs,bridge_write.rs}；P/cctp/tests/{cctp_message,iris_attestation}；H/tests/{bridge_iris_capture,bridge_reconcile,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 協議訊息綁定只有 cctp 一處；重複模板核對與散落 message id 刪除；替換證明、Fast 到期與 canonical 一致原斷言逐條保留；產品關聯歸 bridge-transfer；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-cctp --test cctp_message --test iris_attestation && cargo test --locked --offline -p uniclaviger-host --test bridge_iris_capture --test bridge_reconcile --test bridge_fault`
### I28a bridge-transfer：內容綁定與 digest 操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 步內容綁定與 digest 欄位、域 uniclaviger-bridge-confirmation/v1、欄位順序、長度、數字編碼、可選值標記、nonce、時間與大小寫只由 bridge-transfer 的 digest 操作回答；刪 find_digest 轉傳與重複綁定判斷；既有 digest 向量不變。
- Contract inputs: P01、P04、P06；I27b 的訊息綁定契約。
- Depends on: P01, P04, P06, I27b
- Files: C/bridge-transfer/src/{digest.rs,task.rs}；H/src/host/{bridge.rs,bridge_write.rs}；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_execute,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 橋 digest 綁定只有一處；域、欄位序與可選值編碼逐字不變；任一欄位變更舊確認失效；find_digest 轉傳與重複決策刪除；原 bridge_machine 向量不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_execute --test bridge_fault`
### I28b store：bridge preview 指標替換與 supersede（R1, R4, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: bridge-previews/v1 不可變內容與 bridge-transfers/v1 指標／歷史 CAS（SupersedeStepPreview、CompareSupersede、PointerMismatch、NotReplaceable）只由 store 對應操作機回答；清除 mark／supersede／record_step 等重複決策；store 只在鎖內核條件；原補償與不可把兩檔寫入當單一原子操作不變。
- Contract inputs: P01、P04、P06；I28a 的 digest 契約。
- Depends on: P01, P04, P06, I28a
- Files: P/store/src/{bridge.rs,bridge_preview.rs,lib.rs}；C/bridge-transfer/src/{digest.rs,task.rs}；H/src/host/{bridge.rs,bridge_write.rs}；P/store/tests/{bridge_store,public_surface}；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_execute,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R9, R10
- Done when: 指標替換與 supersede 只有 store 一處；舊 preview 轉 superseded、歷史保留、CAS 衝突不簽送、補償與原命名空間不變；重複決策刪除；原 bridge_store／bridge_execute 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test bridge_store --test public_surface && cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_fault`
### I28c store／bridge-transfer：preview claim 操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ClaimStepPreview 一台機（CompareClaim→Claimed／AlreadyClaimed、ExpiredAtClaim、StalePointer、PointerMismatch、RevisionConflict、IllegalTransition）；鎖內條件與一次 claim 單勝者不變；刪重複 claim 決策與 find_digest 轉傳；原未決不可覆蓋斷言不變。
- Contract inputs: P01、P04、P06；I28b 的替換契約。
- Depends on: P01, P04, P06, I28b
- Files: P/store/src/{bridge.rs,bridge_preview.rs,lib.rs}；C/bridge-transfer/src/task.rs；H/src/host/{bridge.rs,bridge_write.rs}；P/store/tests/{bridge_store,public_surface}；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_execute,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: claim 只有 store 一處且單勝者；過期、重複 claim、stale pointer 與 CAS 衝突原分支保留；未決不可覆蓋；原 bridge_store／bridge_execute 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test bridge_store && cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_execute --test bridge_fault`
### I28d store／bridge-transfer：記簽名與寫進度操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: RecordStepSignature／CloseStepPreview 與 transfer record 每步進度 CAS 只由 store 對應操作機回答；清除 record_step 等重複決策；簽名、凍結與持久進度時序不變；任何不確定送達不得重燒或重簽；原簽名與進度斷言不變。
- Contract inputs: P01、P04、P06；I28c 的 claim 契約。
- Depends on: P01, P04, P06, I28c
- Files: P/store/src/{bridge.rs,bridge_preview.rs,lib.rs}；C/bridge-transfer/src/{digest.rs,task.rs}；H/src/host/{bridge.rs,bridge_write.rs}；P/store/tests/{bridge_store,public_surface}；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_execute,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 記簽名與進度持久化只有 store 一處；重複 record 決策刪除；簽名／凍結／進度與不確定送達不重燒不重簽原案例逐條保留；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test bridge_store --test public_surface && cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_execute --test bridge_fault`
### I28e store：負載清理許可還給 Host（persist_legacy_cleanup）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: load 的 persist_legacy_cleanup 從 store 讀取路徑還給 Host 明示許可：以同一臨界區的清理許可執行 best-effort 清理，原本持鎖路徑不得先釋鎖再重取；保留版本與時間；刪 store 隱性清理決策；原舊 signed transaction fact 清理、歷史與 CAS 競爭不變。
- Contract inputs: P01、P04、P06；I28d 的進度契約。
- Depends on: P01, P04, P06, I28d
- Files: P/store/src/bridge.rs；H/src/host/{bridge.rs,bridge_read.rs,bridge_write.rs}；P/store/tests/bridge_store.rs；H/tests/{bridge_status,bridge_resume,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: store load 不再自行決定清理；Host 以同一鎖臨界區許可執行 best-effort 清理，不先釋鎖重取；原清理失敗容忍、版本、時間與歷史斷言逐條保留；橋查證不因清理失敗而失準；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-store --test bridge_store && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_fault`
### I29a bridge-transfer：approve 寫入步操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: approve 的寫入意圖、收據核對與 execute gate 收回 bridge-transfer／evm 對應操作機；只處理當步、Skip 直接結束、可模擬才產生預覽、未知不重燒、任何一步成功不直接開下一筆寫入；刪 run_* 內重判與跨步共用開關。
- Contract inputs: P01、P04、P06；I28e 的 store 契約。
- Depends on: P01, P04, P06, I28e
- Files: C/bridge-transfer/src/{task.rs,digest.rs}；H/src/host/{bridge.rs,bridge_write.rs}；P/evm/src/task.rs；P/tx-submit/src/task.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_cli,bridge_execute,bridge_modes,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: approve 單步意圖與 gate 只由 bridge-transfer 操作回答；Skip、可模擬才存預覽、明確拒絕停止、單步成功不開下一步、原簽名次數與零廣播分支保留；run_* 重判與共用開關刪除；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_cli --test bridge_execute --test bridge_modes --test bridge_fault`
### I29b bridge-transfer／solana-cctp：burn 寫入步操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: burn 的寫入意圖、收據核對與 execute gate 收回對應操作機；Solana 來源 burn 例外先驗主槽並配置 event，再用實際公鑰重模擬（配置不等於簽名）；刪 run_* 重判與跨步共用開關；原 Solana burn timeout 斷言 sent_bytes.len()=1、續辦零重送不變。
- Contract inputs: P01、P04、P06；I29a 的 approve 契約。
- Depends on: P01, P04, P06, I29a
- Files: C/bridge-transfer/src/{task.rs,digest.rs}；H/src/host/{bridge.rs,bridge_write.rs}；P/solana-cctp/src/task.rs；P/tx-submit/src/task.rs；C/bridge-transfer/tests/bridge_machine.rs；P/solana-cctp/tests/solana_cctp_instruction.rs；H/tests/{bridge_cli,bridge_execute,bridge_modes,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: burn 單步意圖與 gate 唯一；Solana burn event 配置在主槽驗後、實際公鑰重模擬、簽名各一次；source unknown 不重燒；原 sent_bytes.len()=1、續辦零重送與簽名次數斷言逐條保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_cli --test bridge_execute --test bridge_modes --test bridge_fault`
### I29c bridge-transfer／solana-cctp：receive 寫入步操作機（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: receive 的寫入意圖、收據核對與 execute gate 收回對應操作機；同筆證明、已消耗與入帳分開、領取先核原證明、無自動 receive；刪 run_* 重判與跨步共用開關；原零重送與 PossiblySent 分支不變。
- Contract inputs: P01、P04、P06；I29b 的 burn 契約。
- Depends on: P01, P04, P06, I29b
- Files: C/bridge-transfer/src/{task.rs,digest.rs}；H/src/host/{bridge.rs,bridge_write.rs}；P/solana-cctp/src/task.rs；P/evm/src/task.rs；P/tx-submit/src/task.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_cli,bridge_execute,bridge_modes,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: receive 單步意圖與 gate 唯一；已消耗未入帳待核、不自動 receive、不重送與原簽名次數／零廣播斷言逐條保留；run_* 重判刪除；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_cli --test bridge_execute --test bridge_modes --test bridge_fault`
### I29d bridge：廣播分類收斂並撤 provider 推測（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 廣播分類（Accepted、Duplicate、PossiblySent、Rejected、ChainFailed、KnownReject）只由 tx-submit 對應單次操作回答；撤 Host broadcast_artifact 的 provider 推測；原已知拒絕與可能送出不同、超時不當明確失敗、單次廣播斷言不變。
- Contract inputs: P01、P04、P06；I29c 的寫入步契約。
- Depends on: P01, P04, P06, I29c
- Files: H/src/host/{bridge_write.rs,bridge.rs}；P/tx-submit/src/{task.rs,rpc.rs}；P/evm/src/task.rs；P/solana-cctp/src/task.rs；H/tests/{bridge_execute,bridge_submit_diagnostics,bridge_fault,write_acceptance}；P/tx-submit/tests/position_rpc.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 廣播回應分類只有 tx-submit 一處；Host 不再猜 provider 或依字串推測；已知拒絕、可能送出、超時與 Duplicate 原案例逐條保留；原 position_rpc 單次 wire 斷言不變；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-tx-submit --test position_rpc && cargo test --locked --offline -p uniclaviger-host --test bridge_execute --test bridge_submit_diagnostics --test bridge_fault`
### I29e bridge：輪詢表與重查排程歸 runtime（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 步狀態預設 3 次／500 ms 與 Iris 預設等待 300,000 ms／5 s 的輪詢表與時距只屬 Host runtime，不進 machine state；刪重複輪詢決策；原各自獨立於授權 TTL、次數與間隔不變。
- Contract inputs: P01、P04、P06；I29d 的廣播分類契約。
- Depends on: P01, P04, P06, I29d
- Files: H/src/host/{bridge.rs,bridge_write.rs,bridge_read.rs}；C/bridge-transfer/src/{task.rs,status.rs}；P/cctp/src/{task.rs,iris.rs}；H/tests/{bridge_status,bridge_resume,bridge_fault,bridge_iris_capture}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 輪詢與時距只在 runtime；3 次／500 ms 與 300,000 ms／5 s 各自獨立於授權 TTL；重複等待決策刪除；原 fault／iris_capture 次數與時序斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_fault --test bridge_iris_capture`
### I29f bridge：診斷與有界 diagnostics 收斂（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 橋診斷（含 iris_http_error／iris_non_json_response／iris_shape_mismatch／iris_transport_error、httpStatus 等 additive diagnostics）只由對應適配與投影回答，保持有界且不洩密；刪 Host 重複診斷判斷；原 bridge_submit_diagnostics／bridge_iris_capture 斷言不變。
- Contract inputs: P01、P04、P06；I29e 的輪詢契約。
- Depends on: P01, P04, P06, I29e
- Files: H/src/host/{bridge_read.rs,bridge_write.rs,bridge.rs}；P/cctp/src/{iris.rs,task.rs}；P/evm/src/{receipt.rs,task.rs}；P/solana-cctp/src/task.rs；H/tests/{bridge_submit_diagnostics,bridge_iris_capture,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 診斷來源單一、有界、無秘密；additive diagnostics 欄位與原分類逐條保留；Host 不再重判或新增字串解析；原 diagnostics 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_submit_diagnostics --test bridge_iris_capture --test bridge_fault`
### I30a bridge-transfer：候選選擇（SelectMessage）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 候選選擇 SelectMessage 一台機回答 Selected／NoCandidate、SelectionRequired、WrongMessage；零、一、多候選與明示 --message-id 只此 owner 回答；刪 Host 猜測與重複候選判斷；原多候選需明示斷言不變。
- Contract inputs: P01、P04、P06；I29f 的診斷契約。
- Depends on: P01, P04, P06, I29f
- Files: C/bridge-transfer/src/{status.rs,task.rs}；H/src/host/bridge_read.rs；P/store/src/bridge.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_resume,bridge_reconcile,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 候選選擇只有一機一入口；零／一／多候選、錯 message id 與明示值原案例逐條保留；Host 不猜測；原 bridge_status／bridge_resume 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_reconcile --test bridge_fault`
### I30b bridge-transfer：來源歸併與證明確認（ResolveEvidence）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ResolveEvidence 回答 Matched、PendingVerification、Conflicting／IdentityMismatch、InvalidAttestation；來源、訊息、資產、金額、收款與入帳關聯只此 owner；刪 build_status_report、rebuild_with_* 與儲存層各自推導同一狀態的重複分支；原替換證明、403／pending 與 canonical 斷言不變。
- Contract inputs: P01、P04、P06；I30a 的候選契約。
- Depends on: P01, P04, P06, I30a
- Files: C/bridge-transfer/src/{status.rs,task.rs}；H/src/host/bridge_read.rs；P/store/src/bridge.rs；P/cctp/src/message.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_resume,bridge_reconcile,bridge_fault,bridge_iris_capture}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 來源歸併只有 ResolveEvidence 一處；build_status_report／rebuild_with_* 與 store 推導分支刪除；來源／訊息／資產／金額／收款／入帳關聯原案例逐條保留；CAS 結果與本輪觀察分開；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_reconcile --test bridge_fault --test bridge_iris_capture`
### I30c bridge-transfer：入帳證據與已消耗未入帳（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 入帳證據判斷只由 bridge-transfer 的 ResolveEvidence／InspectTransfer 回答；已消耗未證入帳待核、第三方已完成不重送、完成須原入帳證據；刪重複入帳推導；原無重燒與零重送斷言不變。
- Contract inputs: P01、P04、P06；I30b 的來源歸併契約。
- Depends on: P01, P04, P06, I30b
- Files: C/bridge-transfer/src/{status.rs,task.rs}；H/src/host/bridge_read.rs；P/store/src/bridge.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_resume,bridge_reconcile,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 入帳判斷只有一處；已消耗未入帳待核、第三方完成不重送、完成要求原入帳證據原案例逐條保留；原零重燒／零重送斷言維持；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_reconcile --test bridge_fault`
### I30d bridge-transfer：續辦判斷（ResumeTransfer）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: ResumeTransfer（Inspect→Restored、AwaitProof、ReceivePossible、Complete／ManualIntervention）只由對應操作回答；已完成步集合與下一個合法操作；刪 BridgeResumePlan::from_record 的狀態重推與 store 儲存層重複分支；原無原 session／preview 仍可續辦與人工介入斷言不變。
- Contract inputs: P01、P04、P06；I30c 的入帳契約。
- Depends on: P01, P04, P06, I30c
- Files: C/bridge-transfer/src/{status.rs,task.rs}；H/src/host/bridge_read.rs；P/store/src/bridge.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_resume,bridge_reconcile,bridge_fault}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 續辦判斷只有一處；不新建原 session／preview、已完成步集合與合法下一步原案例逐條保留；舊 from_record 重推分支刪除或收為唯一私有規則；無重燒；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_reconcile --test bridge_fault`
### I30e bridge-transfer：重查與證明刷新（InspectTransfer／RefreshProof）（R1, R4, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: InspectTransfer 與 RefreshProof 各機回答進度、全程狀態、建議與 Ready／Pending／Expired／RateLimited／InvalidProof；只查原筆 Iris、同一筆更新證明不給簽送權；status/resume/reattest／兩種查找與 receive 共用同一答案；刪重複推導；原 403、Fast 到期與替換拒絕不變。
- Contract inputs: P01、P04、P06；I30d 的續辦契約。
- Depends on: P01, P04, P06, I30d
- Files: C/bridge-transfer/src/{status.rs,task.rs}；H/src/host/{bridge_read.rs,bridge_write.rs}；P/cctp/src/{iris.rs,message.rs}；P/store/src/bridge.rs；C/bridge-transfer/tests/bridge_machine.rs；H/tests/{bridge_status,bridge_resume,bridge_reconcile,bridge_fault,bridge_iris_capture}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R10
- Done when: 重查與刷新各為獨立機且共用同一答案；無簽名、無重燒、無自動 receive；Iris 限流、過期、未明與原 ingress 分支逐條保留；原測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer --test bridge_machine && cargo test --locked --offline -p uniclaviger-host --test bridge_status --test bridge_resume --test bridge_reconcile --test bridge_fault --test bridge_iris_capture`
### I31a position 報表投影（tx-output/v2）（R1, R2, R3, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: position 報表只由 terminal 的唯一對外投影回答；文字與 JSON 同源、精確數值、null 原因、error、additive diagnostics、stepResult 與 submitted 三態、退出碼 0/1/2 逐字不變；刪 D/{position,contracts,shapes} 與各層重複映射、hosted_exit_code 與報表上的判斷方法；前片已遷責任不再重建。
- Contract inputs: P01、P02、P03、P06；I30e 的狀態契約；contracts/position/tx-output-v2.schema.json 與 fixtures（唯讀）。
- Depends on: P01, P02, P03, P06, I30e
- Files: D/src/{position.rs,contracts.rs,shapes.rs}；P/terminal/src/{position_output.rs,render.rs,lib.rs}；H/src/{position_cli.rs,host/bridge.rs}（position 投影接線）；D/tests/{position_data,write_data,oracle_data}；P/terminal/tests/{position_cli,write_projection,public_surface}；H/tests/{position_docs,bridge_compatibility,public_surface}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R6, R7, R8, R9, R10
- Done when: position 報表只有 terminal 一入口；hosted_exit_code 與重複映射、報表判斷方法刪除；tx-output/v2 文字與 JSON 對照 schema 與原 fixture 逐欄一致；退出碼與 stderr 規則不變；原 position_cli／position_docs 斷言保留；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test position_cli --test write_projection --test public_surface && cargo test --locked --offline -p uniclaviger-host --test position_docs --test bridge_compatibility --test position_cli`
### I31b bridge 報表投影（bridge-output/v1）（R1, R4, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: bridge 報表只由 terminal 的唯一投影回答；stepResult 與 transferStatus 分列、submitted 三態、精確十進位字串、nullable 與 missingReasons、診斷有界、退出碼 0/1/2 與文字／JSON 同源不變；刪 D/bridge 與各層重複映射、hosted_exit_code 與報表判斷方法；前片已遷責任不再重建。
- Contract inputs: P01、P02、P04、P06；I31a 的投影模式；contracts/bridge/bridge-output-v1.schema.json 與 fixtures（唯讀）。
- Depends on: P01, P02, P04, P06, I31a
- Files: D/src/bridge.rs；P/terminal/src/{bridge_output.rs,render.rs,lib.rs}；H/src/{bridge_cli.rs,host/bridge.rs,host/bridge_read.rs}；D/tests/bridge_data.rs；P/terminal/tests/{bridge_cli,public_surface}；H/tests/{bridge_docs,bridge_compatibility,bridge_cli}；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R4, R6, R7, R8, R9, R10
- Done when: bridge 報表只有 terminal 一入口；hosted_exit_code 與重複映射、報表判斷方法刪除；bridge-output/v1 文字與 JSON 對照 schema 與原 golden fixture 逐欄一致；stepResult／transferStatus／submitted 三態與退出碼不變；原 bridge_flags 與 docs 測試全綠；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal --test bridge_cli --test public_surface && cargo test --locked --offline -p uniclaviger-host --test bridge_docs --test bridge_compatibility --test bridge_cli --test bridge_status`
### I32 撤銷 task-contract crate 與最後集中登記（24→23）（R1, R5, R6, R7, R8, R9, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 最後一個 descriptor 遷走後同片刪除 TaskKind、TaskSignature、TaskContract、WriteAuthority 共用登記、相應空檔、crate 及依賴，workspace members 24→23；原 task-contract 測試按主題散入 K／D／各 owner／H 現有測試後仍通過；保留 Host 分離的 binding、position preview、bridge record、bridge preview、精確簽名與廣播能力，不建集中替身；公開面掃描無集中登記。
- Contract inputs: P01、P06；I31b 及所有先前切片已撤其相應 descriptor。
- Depends on: P01, P06, I31b
- Files: C/task-contract/{src/lib.rs,src/contracts.rs,Cargo.toml}（刪除）；Cargo.toml；Cargo.lock；各 crate 的 lib.rs 與 Cargo.toml（只撤 task-contract 依賴與 re-export）；D/src/contracts.rs；C/task-contract/tests/{contracts,position_contracts,bridge_contracts,public_surface}.rs（按原主題移入 K/D/各 owner/H 現有測試後刪除）；H/tests/{boundaries,public_surface,contract_suite,write_boundaries}；root AGENTS.md、docs/architecture.md、docs/knowledge-base-index.md、各 crate AGENTS 與 maps；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R5, R6, R7, R8, R9, R10
- Done when: workspace members 精確 23 且 crates/components/task-contract 不存在；源碼與公開面無 TaskKind／TaskSignature／TaskContract／WriteAuthority 集中登記；效果入口唯一、錯接拒絕、不可越權由 H/{boundaries,public_surface,contract_suite} 同等嚴格驗證；原 task-contract 測試按主題保留而非刪除；結構斷言（含 bridge_docs 原 24 crates／stale／278）更新為同等嚴格實體與數量，不放寬；不新增 crate 或 schema；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline --workspace --all-targets && cargo test --locked --offline --workspace --doc`
### I33 整合閘門與最終驗收（R1, R2, R3, R4, R5, R6, R7, R8, R9, R10, R11）
- Group: 實作工作
- Contract: no
- Contract outputs: 全部 32 片整合後獨立重跑四項工程閘門與受影響切片 Verify：cargo fmt --all -- --check、cargo check --locked --offline --workspace --all-targets、cargo test --locked --offline --workspace --all-targets、cargo test --locked --offline --workspace --doc；加跑 fixture／plugin 驗證腳本與 branch_map_rust.py --diff 各受影響單位；核對 23 crates、無 plans/ 修改、無新增 crate／schema／秘密；任何同一輸入矛盾斷言隔離回報，不自行放寬。
- Contract inputs: 所有 P01–P06 與 I02a–I32 的合併結果；R1–R11 原驗收條件。
- Depends on: P01, P02, P03, P04, P05, P06, I32
- Files: 全樹唯讀驗證；不修改 plans/；必要時只更新本切片受影響 docs/maps 與結構斷言（不得放寬）；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R3, R4, R5, R6, R7, R8, R9, R10, R11
- Done when: 四項閘門全綠（mainnet_smoke 的 4 個 #[ignore] 保持 ignored，不要求使用者操作或真實交易）；python3 scripts/validate_bridge_fixtures.py、validate_iris_http_fixtures.py、validate_evm_submit_fixtures.py、validate_evm_reconcile_fixtures.py、validate-agent-plugin.py 全通過；workspace 23 members；branch_map --diff 對所有受影響單位無未處理差異或明示未驗；git diff --stat 不含 plans/；R1–R11 逐條可判定；矛盾項另列未證與選項；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，原業務斷言與零效果逐條保留，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo fmt --all -- --check && cargo check --locked --offline --workspace --all-targets && cargo test --locked --offline --workspace --all-targets && cargo test --locked --offline --workspace --doc && python3 scripts/validate_bridge_fixtures.py && python3 scripts/validate_iris_http_fixtures.py && python3 scripts/validate_evm_submit_fixtures.py && python3 scripts/validate_evm_reconcile_fixtures.py && python3 scripts/validate-agent-plugin.py`

### I11f 統一 positions 查詢歸屬與完整 reconcile 語意（董事長裁決方案 A：以完整 reconcile 為單一語意）（R1, R2, R6, R7, R8, R10）
- Group: 實作工作
- Contract: no
- Contract outputs: 以「完整 reconcile」為單一語意：positions 查詢與完整 reconcile 共用同一歸屬／同帳戶跨來源身分／同值合併／衝突偵測／欄位適用性實作；F1 缺唯一鍵合成 raw key、MissingUniqueKey issue、raw_missing_keys 抑制 UnknownProduct；F2 過濾 vault/strategy underlying borrow；F3 其他錢包／網路 observation 與 issue 靜默過濾；F4 完整 catalog／issue 映射（unit mismatch ContractViolation、MissingReason 全表映射、WithdrawTicketUnlinked/Expired、UnknownProduct 文案）；F5 record issue 過濾與 withdraw ticket account 同時匹配 ticket/reserve/vault；F6 conflict canonical pair／排序／去重（相同 incoming+detected 合一）；F7 observation canonical ordering（全物件排序）；AttributedDataset／SealReport 所需的 AttributedFieldApplicability 事實由單一語意資料導出；刪除 query projection 獨有差異語意（explicit OwnerMismatch foreign issues、保留 incoming 順序、query-only 排序、ticket-only 帳戶、incoming+detected conflict 各一筆、catalog 問題與 gap issues 分離）與 I11a 兩個具名差異 projection；Host ReconcilePositions 補 SourceMap；query 對外輸出按單一語意改變，相關測試期望同步更新（非衝突斷言保留、不得刪測試）。
- Contract inputs: P01、P02、P06；I11a–I11e 已合併的 reconcile 與 positions-query 實作；I12 SealReport；item 486 董事長裁決方案 A。
- Depends on: P01, P02, P06, I11e, I13a
- Files: C/position-reconcile/src/reconcile/{mod,session,requirements,tests}.rs；C/position-reconcile/tests/{reconcile_flow,public_surface}.rs；C/positions-query/src/query/{seal,session}.rs；C/positions-query/src/tests/query.rs；C/positions-query/tests/{query_task,public_surface}.rs；D/src/contracts.rs 與 D/tests/data.rs（如交換形狀必要）；H/src/host/mod.rs；H/tests/{acceptance,contract_suite,wiring,position_flow}.rs；＋本片受影響 crate AGENTS.md、docs 與 maps（R10）
- R#: R1, R2, R6, R7, R8, R10
- Done when: 查詢與完整 reconcile 對同一輸入的歸屬／身分／合併／衝突／適用性只有一套實作與一個答案，且為完整 reconcile 的 F1–F7 語意；query projection 獨有差異語意與 I11a 兩個具名差異 projection 已清退；AttributedFieldApplicability 等 SealReport 必需事實由單一語意資料導出；query 輸出與相關測試期望按裁決收斂為單一、非衝突斷言保留且不刪測試；SourceMap 由 Host 供給 ReconcilePositions；共同門檻：依本檔共用規則同片清退舊 path／shim／delegate／dual path，owner machine! 逐格關閉 open，結構斷言更新為同等嚴格，docs／AGENTS／maps／skills 同步（R10）。
- Verify: `cargo test --locked --offline -p uniclaviger-component-position-reconcile --test reconcile_flow --test public_surface && cargo test --locked --offline -p uniclaviger-component-positions-query --test query_task --test public_surface && cargo test --locked --offline -p uniclaviger-host --test acceptance --test contract_suite --test wiring --test position_flow`

## R1–R11 ↔ T# 覆蓋表（雙向）
### R# → T#
| R# | 覆蓋的 T# |
|---|---|
| R1 | P02, P03, P04, P05, P06, I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31a, I31b, I32, I33 |
| R2 | P02, P03, P06, I03a, I03d, I03e, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I31a, I33 |
| R3 | P02, P03, P06, I04a, I10d, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I31a, I33 |
| R4 | P02, P04, P06, I03b, I03c, I03f, I03g, I04a, I04b, I04c, I04d, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31b, I33 |
| R5 | P02, P05, I02c, I04a, I04b, I04c, I04d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I32, I33 |
| R6 | P01, P02, P03, P04, P05, I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31a, I31b, I32, I33 |
| R7 | P01, I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31a, I31b, I32, I33 |
| R8 | P01, I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31a, I31b, I32, I33 |
| R9 | P02, P03, P04, P05, P06, I07, I20d, I21b, I28b, I31a, I31b, I32, I33 |
| R10 | P01, I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I17d, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e, I25f, I26a, I26b, I26c, I26d, I26e, I27a, I27b, I28a, I28b, I28c, I28d, I28e, I29a, I29b, I29c, I29d, I29e, I29f, I30a, I30b, I30c, I30d, I30e, I31a, I31b, I32, I33 |
| R11 | P01, I33 |

### T# → R#
| T# | R# |
|---|---|
| P01 | R6, R7, R8, R10, R11 |
| P02 | R1, R2, R3, R4, R5, R6, R9 |
| P03 | R1, R2, R3, R6, R9 |
| P04 | R1, R4, R6, R9 |
| P05 | R1, R5, R6, R9 |
| P06 | R1, R2, R3, R4, R9 |
| I02a | R1, R6, R7, R8, R10 |
| I02b | R1, R6, R7, R8, R10 |
| I02c | R1, R5, R6, R7, R8, R10 |
| I03a | R1, R2, R6, R7, R8, R10 |
| I03b | R1, R4, R6, R7, R8, R10 |
| I03c | R1, R4, R6, R7, R8, R10 |
| I03d | R1, R2, R6, R7, R8, R10 |
| I03e | R1, R2, R6, R7, R8, R10 |
| I03f | R1, R4, R6, R7, R8, R10 |
| I03g | R1, R4, R6, R7, R8, R10 |
| I04a | R1, R3, R4, R5, R6, R7, R8, R10 |
| I04b | R1, R4, R5, R6, R7, R8, R10 |
| I04c | R1, R4, R5, R6, R7, R8, R10 |
| I04d | R1, R4, R5, R6, R7, R8, R10 |
| I05a | R1, R2, R6, R7, R8, R10 |
| I05b | R1, R2, R6, R7, R8, R10 |
| I05c | R1, R2, R6, R7, R8, R10 |
| I05d | R1, R2, R6, R7, R8, R10 |
| I05e | R1, R2, R6, R7, R8, R10 |
| I06a | R1, R2, R6, R7, R8, R10 |
| I06b | R1, R2, R6, R7, R8, R10 |
| I06c | R1, R2, R6, R7, R8, R10 |
| I07 | R1, R2, R6, R7, R8, R9, R10 |
| I08a | R1, R2, R6, R7, R8, R10 |
| I08b | R1, R2, R6, R7, R8, R10 |
| I08c | R1, R2, R6, R7, R8, R10 |
| I08d | R1, R2, R6, R7, R8, R10 |
| I08e | R1, R2, R6, R7, R8, R10 |
| I09a | R1, R2, R6, R7, R8, R10 |
| I09b | R1, R2, R6, R7, R8, R10 |
| I09c | R1, R2, R6, R7, R8, R10 |
| I09d | R1, R2, R6, R7, R8, R10 |
| I09e | R1, R2, R6, R7, R8, R10 |
| I09f | R1, R2, R6, R7, R8, R10 |
| I10a | R1, R2, R6, R7, R8, R10 |
| I10b | R1, R2, R6, R7, R8, R10 |
| I10c | R1, R2, R6, R7, R8, R10 |
| I10d | R1, R2, R3, R6, R7, R8, R10 |
| I11a | R1, R2, R6, R7, R8, R10 |
| I11b | R1, R2, R6, R7, R8, R10 |
| I11c | R1, R2, R6, R7, R8, R10 |
| I11d | R1, R2, R6, R7, R8, R10 |
| I11e | R1, R2, R6, R7, R8, R10 |
| I11f | R1, R2, R6, R7, R8, R10 |
| I12 | R1, R2, R6, R7, R8, R10 |
| I13a | R1, R2, R3, R6, R7, R8, R10 |
| I13b | R1, R2, R3, R6, R7, R8, R10 |
| I13c | R1, R2, R3, R6, R7, R8, R10 |
| I14a | R1, R3, R6, R7, R8, R10 |
| I14b | R1, R3, R6, R7, R8, R10 |
| I14c | R1, R3, R6, R7, R8, R10 |
| I14d | R1, R3, R6, R7, R8, R10 |
| I15a | R1, R3, R6, R7, R8, R10 |
| I15b | R1, R3, R6, R7, R8, R10 |
| I15c | R1, R3, R6, R7, R8, R10 |
| I16a | R1, R3, R6, R7, R8, R10 |
| I16b | R1, R3, R6, R7, R8, R10 |
| I16c | R1, R3, R6, R7, R8, R10 |
| I16d | R1, R3, R6, R7, R8, R10 |
| I16e | R1, R3, R6, R7, R8, R10 |
| I16f | R1, R3, R6, R7, R8, R10 |
| I17a | R1, R3, R6, R7, R8, R10 |
| I17b | R1, R3, R6, R7, R8, R10 |
| I17c | R1, R3, R6, R7, R8, R10 |
| I17d | R1, R3, R6, R7, R8, R10 |
| I18a | R1, R3, R6, R7, R8, R10 |
| I18b | R1, R3, R6, R7, R8, R10 |
| I18c | R1, R3, R6, R7, R8, R10 |
| I18d | R1, R3, R6, R7, R8, R10 |
| I18e | R1, R3, R6, R7, R8, R10 |
| I19a | R1, R3, R6, R7, R8, R10 |
| I19b | R1, R3, R6, R7, R8, R10 |
| I20a | R1, R3, R6, R7, R8, R10 |
| I20b | R1, R3, R6, R7, R8, R10 |
| I20c | R1, R3, R6, R7, R8, R10 |
| I20d | R1, R3, R6, R7, R8, R9, R10 |
| I21a | R1, R5, R6, R7, R8, R10 |
| I21b | R1, R5, R6, R7, R8, R9, R10 |
| I22a | R5, R6, R7, R8, R10 |
| I22b | R5, R6, R7, R8, R10 |
| I22c | R5, R6, R7, R8, R10 |
| I22d | R5, R6, R7, R8, R10 |
| I22e | R5, R6, R7, R8, R10 |
| I23a | R1, R4, R5, R6, R7, R8, R10 |
| I23b | R1, R4, R5, R6, R7, R8, R10 |
| I23c | R1, R4, R5, R6, R7, R8, R10 |
| I24a | R1, R4, R6, R7, R8, R10 |
| I24b | R1, R4, R6, R7, R8, R10 |
| I24c | R1, R4, R6, R7, R8, R10 |
| I24d | R1, R4, R6, R7, R8, R10 |
| I25a | R1, R4, R6, R7, R8, R10 |
| I25b | R1, R4, R6, R7, R8, R10 |
| I25c | R1, R4, R6, R7, R8, R10 |
| I25d | R1, R4, R6, R7, R8, R10 |
| I25e | R1, R4, R6, R7, R8, R10 |
| I25f | R1, R4, R6, R7, R8, R10 |
| I26a | R1, R4, R6, R7, R8, R10 |
| I26b | R1, R4, R6, R7, R8, R10 |
| I26c | R1, R4, R6, R7, R8, R10 |
| I26d | R1, R4, R6, R7, R8, R10 |
| I26e | R1, R4, R6, R7, R8, R10 |
| I27a | R1, R4, R6, R7, R8, R10 |
| I27b | R1, R4, R6, R7, R8, R10 |
| I28a | R1, R4, R6, R7, R8, R10 |
| I28b | R1, R4, R6, R7, R8, R9, R10 |
| I28c | R1, R4, R6, R7, R8, R10 |
| I28d | R1, R4, R6, R7, R8, R10 |
| I28e | R1, R4, R6, R7, R8, R10 |
| I29a | R1, R4, R6, R7, R8, R10 |
| I29b | R1, R4, R6, R7, R8, R10 |
| I29c | R1, R4, R6, R7, R8, R10 |
| I29d | R1, R4, R6, R7, R8, R10 |
| I29e | R1, R4, R6, R7, R8, R10 |
| I29f | R1, R4, R6, R7, R8, R10 |
| I30a | R1, R4, R6, R7, R8, R10 |
| I30b | R1, R4, R6, R7, R8, R10 |
| I30c | R1, R4, R6, R7, R8, R10 |
| I30d | R1, R4, R6, R7, R8, R10 |
| I30e | R1, R4, R6, R7, R8, R10 |
| I31a | R1, R2, R3, R6, R7, R8, R9, R10 |
| I31b | R1, R4, R6, R7, R8, R9, R10 |
| I32 | R1, R5, R6, R7, R8, R9, R10 |
| I33 | R1, R2, R3, R4, R5, R6, R7, R8, R9, R10, R11 |

### 覆蓋說明

- R1–R11 全部至少被一個前置或實作 T 明確引用；每個 T 的 `R#` 欄位即為 T→R 方向，上表 R→T 為反向索引，兩向一致。
- R11 由 I33 的整合閘門與 P01 的表單驗證子命令承擔；其餘每片 Verify 皆為 R11 必經整合閘門的子集，不另立重複閘門。
- R8 的「32 片」落點：切片 01 = P01；切片 02–32 分別由 I02a–I32 逐片承擔；I33 確認 23 members 與無集中登記。R7 的清退、R6 的方法論不變量與 R10 的文件同步已逐片寫入各 T 的 Done when 共同門檻。

## 各組最大並行度與依賴關係說明

| 組 | T 數 | 最大並行度 | 可並行的條件與說明 |
|---|---:|---:|---|
| 前置工作 | 6 | 6 | P01–P06 彼此無 Depends on，檔案互不重疊，可同時開工；完成後一次合併，作為實作契約基線。 |
| 實作工作 | 122 | 1 | `architecture.md` §8 明定「下列是順序清單…前片通過才開下一片」，且多片共用 `H/src/host/*`、`D/src/*`、各 crate 的 `lib.rs`／任務檔，不能並行編輯同一檔；每片 Depends on 僅列必要前置契約（P01／P06＋本領域契約 P02–P05）與前一合法切片，未列與本片無關的依賴。 |

**依賴關係實際內容**（均為必要依賴，無裝飾性邊）：

1. 所有實作 T 依賴 P01（`machine!` 顯式拒絕／關閉 open 的表單能力）與 P06（oracle 基線）；本領域資料契約依賴 P02（共用中立事實／形狀）、P03（倉位／寫入／Scope／catalog 形狀）、P04（bridge 形狀）、P05（signer 形狀）中實際使用者。
2. 每一片的 `Depends on` 另含前一合法切片（切片 02 起順序鏈：I02a→I02b→I02c→I03a→…→I32→I33），這是 `architecture.md` §8 的硬性「前片通過才開下一片」與共享檔案之必然，不是額外依賴。
3. 同一片內「逐項」操作已各拆一片並依架構列舉順序串接（如 I05a→I05b→I05c→I05d→I05e；I09b→…→I09f；I18a→…→I18e；I22a→…→I22e；I29a→…→I29f）；未拆出的跨片依賴一律不寫入，例如 I24 不依賴 I25，I31 只依賴 I30e 與對應報表前置。
4. 前置工作之間零依賴；P03/P04/P05 不依賴 P01，因資料層不呼叫新表單能力；P06 只讀既有檔案，不依賴 P02–P05 的新型別。
