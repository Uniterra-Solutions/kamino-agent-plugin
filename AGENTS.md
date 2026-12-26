# kamino-agent-plugin — 專案知識庫索引

本專案是 Rust 2024 workspace，按五層責任拆為 20 個 crate（`crates/<layer>/<crate>`）：`kernel`、`data`、`components`、`plugins`、`host`，另有排除於 workspace／建置之外的唯讀 `vendor/klend` 快照。`host` 提供兩個獨立執行檔：`kamino-agent`（CLI Host，只讀查詢、binding、報告與四個 v2 持倉管理命令，不讀金鑰）與 `kamino-signer`（獨立 Signer Host，擁有金鑰解密／簽名與 control socket）。

本檔只做專案總覽與索引，**不重複任何 member 的 branch table**；每個 crate 的決策分支表、引用與選路圖在其目錄的 `AGENTS.md`（研究表 `study` 區塊由 `engineering-judgement-toolkit/manage-repo-knowledge-base` 腳本維護）。產品需求與驗收原文見 `plans/`（唯讀），架構圖解與操作細節見 `README.md` 與 `docs/`。

## 五層 20 crate 架構地圖與依賴方向

依賴方向只有由外向內，層間以 Cargo 套件邊界與 `compile_fail` doctest／原始碼掃描測試約束：

- `kernel`（1 crate）：無依賴，只有 `machine!`／`data!` 形式巨集與形式驗證，無業務名詞。
- `data`（1 crate）：依賴 `kernel`，純跨邊界資料形狀、受檢建構與契約；不含判斷方法。
- `components`（5 crates）：依賴 `kernel`、`data` 與共用宣告 `task-contract`；各能力只透過自己的任務狀態機對外，不做 I/O，不命名 plugins／host。
- `plugins`（11 crates）：依賴 `kernel`、`data`（及共用宣告）；各自封裝外部 I/O 邊界或領域規則與任務狀態機，插件之間互不依賴（`scope` 只依賴 `kernel`、`data`；`openssl-signer` 只由 Signer Host 使用）。
- `host`（2 crates）：唯一組裝層，注入時鐘／I/O／store／signer／transport，透過公開任務契約協調；`kamino-signer` 不依賴 CLI Host。

| 層 | crate（套件） | 職責與入口摘要 | 分支列數 | 知識庫 |
| --- | --- | --- | ---: | --- |
| kernel | `crates/kernel/form`（`kamino-agent-kernel`） | `machine!`／`data!` 宣告、`validate_machine*`／`validate_data`、編譯期形式檢查 | 66 | [`crates/kernel/form/AGENTS.md`](crates/kernel/form/AGENTS.md) |
| data | `crates/data/shared`（`kamino-agent-data`） | `shapes`／`contracts`／`positions`／`write`（v1）／`position`（v2 凍結形狀與錯誤、`tx-output/v2`）／`oracle`／`signer` 純資料 | 146 | [`crates/data/shared/AGENTS.md`](crates/data/shared/AGENTS.md) |
| components | `crates/components/task-contract` | 元件層共用抽象任務、寫入授權與結果分類宣告（無分支的宣告 crate） | 0 | [`crates/components/task-contract/AGENTS.md`](crates/components/task-contract/AGENTS.md) |
| components | `crates/components/wallet-binding` | 地址驗證、binding 決策、`BindingTask` 狀態機 | 56 | [`crates/components/wallet-binding/AGENTS.md`](crates/components/wallet-binding/AGENTS.md) |
| components | `crates/components/positions-query` | 查詢任務狀態機、覆蓋率縮減、報告封存與缺口 | 43 | [`crates/components/positions-query/AGENTS.md`](crates/components/positions-query/AGENTS.md) |
| components | `crates/components/position-reconcile` | 持倉歸屬、去重、衝突、欄位目錄與核對任務 | 54 | [`crates/components/position-reconcile/AGENTS.md`](crates/components/position-reconcile/AGENTS.md) |
| components | `crates/components/write-transaction` | 意圖驗證、v2 確認 digest／TTL／claim、政策界限、單次簽名／不重簽／送達追蹤（另有 v1 task） | 172 | [`crates/components/write-transaction/AGENTS.md`](crates/components/write-transaction/AGENTS.md) |
| plugins | `crates/plugins/portfolio` | Portfolio 單一 `GET /portfolio/{wallet}` 八 sections 解析／轉譯／缺口 | 72 | [`crates/plugins/portfolio/AGENTS.md`](crates/plugins/portfolio/AGENTS.md) |
| plugins | `crates/plugins/klend` | KLend 帳戶掃描／解碼／精算、四操作交易規劃、stale 刷新與 Farm V2 同步、T24 模擬證據與收據 | 180 | [`crates/plugins/klend/AGENTS.md`](crates/plugins/klend/AGENTS.md) |
| plugins | `crates/plugins/metrics` | Metrics 五端點補讀、來源品質／catalog unit／缺失原因 | 62 | [`crates/plugins/metrics/AGENTS.md`](crates/plugins/metrics/AGENTS.md) |
| plugins | `crates/plugins/scope` | Scope OraclePrices 單一 entry 解碼、受檢價格事實、`SimulationOnly` | 44 | [`crates/plugins/scope/AGENTS.md`](crates/plugins/scope/AGENTS.md) |
| plugins | `crates/plugins/rpc` | 通用 JSON-RPC／URL／逾時／錯誤分類、單端點帳戶掃描與單批讀取 | 120 | [`crates/plugins/rpc/AGENTS.md`](crates/plugins/rpc/AGENTS.md) |
| plugins | `crates/plugins/solana-tx` | v0／ALT 編譯、1,232-byte 界限、digest、簽名組裝與嚴格驗簽 | 103 | [`crates/plugins/solana-tx/AGENTS.md`](crates/plugins/solana-tx/AGENTS.md) |
| plugins | `crates/plugins/tx-submit` | blockhash／fee／rent／balance／simulate／send（同 bytes 有限重送）／status 與分類 | 83 | [`crates/plugins/tx-submit/AGENTS.md`](crates/plugins/tx-submit/AGENTS.md) |
| plugins | `crates/plugins/signer-client` | Unix sign socket client（`GetIdentity`／`SignMessage`）與協議資料 | 43 | [`crates/plugins/signer-client/AGENTS.md`](crates/plugins/signer-client/AGENTS.md) |
| plugins | `crates/plugins/openssl-signer` | OpenSSL EVP Ed25519 解密／簽名／驗簽、key-file 權限、passphrase zeroize/mlock | 61 | [`crates/plugins/openssl-signer/AGENTS.md`](crates/plugins/openssl-signer/AGENTS.md) |
| plugins | `crates/plugins/store` | 本機設定、跨行程鎖／CAS conditional write、v2 preview 紀錄（atomic write／claim／signature） | 98 | [`crates/plugins/store/AGENTS.md`](crates/plugins/store/AGENTS.md) |
| plugins | `crates/plugins/terminal` | v2 命令 argv 解析與拒絕矩陣、`tx-output/v2`／`cli-output/v1` 投影、exit code、敏感掃描 | 147 | [`crates/plugins/terminal/AGENTS.md`](crates/plugins/terminal/AGENTS.md) |
| host | `crates/host/cli`（`kamino-agent-host`） | Host 行動者、唯一時鐘、互斥寫入授權、生命週期、插件組裝與 `kamino-agent` CLI | 203 | [`crates/host/cli/AGENTS.md`](crates/host/cli/AGENTS.md) |
| host | `crates/host/signer`（`kamino-agent-host-signer`） | `kamino-signer`（`serve`／`unlock`／`lock`／`status`）、分離 sign/control socket、快取解鎖狀態機與審計 | 159 | [`crates/host/signer/AGENTS.md`](crates/host/signer/AGENTS.md) |

合計 1,912 條保留分支列；各 crate 表格內被判定為內部不可觀察或重複實作細節的候選，已由腳本 `--prune` 收起並保留 fingerprint 於 `<!-- branch-map: … -->` 記錄（掃描器回報 `--diff` 無 added／changed／removed／pending）。`vendor/` 不是 workspace member（`exclude`），不建立 branch table。

### 知識庫邊界與掃描工具限制

- 每個 member 的 `AGENTS.md` 在 `<!-- study:begin -->` 內含 `## Branches` 表與每個入口一張 rendered mermaid `flowchart TD`；`id`／site／trigger／branch-map 由腳本擁有，作者只填 branch／behaviour／example 與必要 `partial:` notes。
- 本倉的 `kamino_agent_kernel::machine!` 使用自訂表格 DSL（`initial`／`states`／`terminal`／`events`／`open`／`transitions`），不是掃描器內建展開的 `machine X; table { Row => { Event => Cell } }` 形式；掃描器在所有 crate 報 `machine_tables: 0` 並把 `machine!` 計入 `macros_unexpanded`。因此狀態機 transition cells 不在自動表內，**狀態機的完整合法轉移以各 crate 的 `src/task.rs`／`*_task.rs` 原始碼及 `machine!` 宣告為準**；表格與圖只列舉函式內可觀察分支，不假造 transition rows。
- 每個 member 的表格保留該 crate 主要公開入口與可觀察分支；深層 parser／renderer／數學 helper 經判斷不形成 caller 可觀察差異（或由更高層契約統一投影）者已 prune。若日後行為改變，`--diff` 會回報新增或改動 candidate，再逐列判定。

## 關鍵契約與任務狀態機入口

- **形式層**：`machine!`／`data!` 巨集（`crates/kernel/form/src/lib.rs`）；`validate_machine*` 與 `validate_data` 回固定 `KernelError`；compile-fail doctest 覆蓋缺失 cell、不可達狀態、重複 cell、型別錯與越界欄位可見性。
- **共用元件契約**：只開放任務狀態機／session／declared input-answer-outcome 型別；內部 reader/decode/wire/helper 私有並有 compile_fail + 邊界測試。入口看各 crate 的 `binding_flow`、`query_flow`、`position_confirmation_flow`、`position_policy_flow`、`position_execution_flow`、`write_intent_flow`、`write_execution_flow` 等。
- **插件契約**：`klend_read_flow`、`rpc_exchange_flow`、`scope_decode_flow`、`portfolio_flow`（見 `src/task.rs`）、`metrics_flow`、`solana_compile_flow` 等 `machine!`、`tx_submit_flow`、`store_write_flow`、`terminal_task`／`write_confirmation_flow`；Host 只透過注入埠與公開任務交換資料。
- **v2 持倉模型與錯誤**：`kamino-agent-data::position` 定義凍結 `PositionRequest`／`PositionAction`／`PositionSnapshot`／`PositionPlan`／`SimulationReceipt`／`PositionReport`／`PositionError`；`PositionTask` 是正式唯一決策門，舊裸 plan 入口遇受限輸入拒絕。確認 digest domain 為 `kamino-write-confirmation/v2`（SHA-256 canonical payload），TTL 固定 300,000 ms，`now >= expiresAt` 過期且拒絕時鐘倒退；preview 存 `position-previews/v2/<digest>.json`，跨程序鎖＋CAS 一次性 claim。
- **狀態與退場**：`tx-output/v2` 的 `status` 為 `simulated`、`confirmed`、`refused`、`simulation_failed`、`needs_preview`、`failed`、`rejected`、`unknown`；`simulated`／`confirmed` exit 0，其餘業務狀態 exit 1，語法／help 以外錯誤只寫 stderr，語法錯誤 exit 2。只有 `confirmed`／`finalized` 且 `err=null` 才可入帳；`processed` 不算成交；送出後不明永遠保留本地 signature 並先查 `getSignatureStatuses`，不得重簽。
- **簽名與金鑰邊界**：`kamino-agent` CLI 不連結 OpenSSL、不讀 key／passphrase、不碰 OS keychain，只連 Unix sign socket（`GetIdentity`／`SignMessage`）；`kamino-signer` 擁有加密 PKCS#8、0500/0600 key 檔檢查、`mlock`／zeroize、sign/control socket 分離、peer UID 與快取解鎖生命週期；`hardware` provider 只保留 enum／錯誤碼且 fail-closed。

## CLI 操作與目前限制

- 唯讀／binding：`bind`、`view`／`show`、`unbind`／`clear`、`query`／`positions`，可加 `--json`、`--network <mainnet-beta|devnet|testnet>`、`--config <id>`、`--rpc-url`、`--portfolio-url`、`--metrics-url`；只支援真實 `mainnet-beta`，`devnet`／`testnet` 在送出任何 HTTP/RPC 前以 `UnsupportedNetwork` 拒絕。端點優先序 CLI flag > 環境變數 > 內建預設（`https://api.mainnet-beta.solana.com`／`https://api.kamino.finance`）。
- 四個 v2 手動持倉管理命令（只支援 `mainnet-beta`）：`deposit-collateral --liquidity-base-units N`、`withdraw-collateral (--collateral-base-units N | --all)`、`repay --liquidity-base-units N`、`borrow --liquidity-base-units N`；共用 `--market`／`--reserve`／`--obligation`／`--wallet`／`--json`／`--config`／`--rpc-url`／`--signer-socket`（execute-only）／`--simulate-only`／`--execute --confirm-digest <64 hex>`。金額需 canonical ASCII 十進位 `1..=18446744073709551614`；`repay --all` 無效；`deposit` 可於無持倉且未指定 `--obligation` 時原子建立 Vanilla obligation（其餘操作不自動建倉）。
- **預設模擬**：不帶模式旗標與 `--simulate-only` 完全等效：只讀單一 RPC、建立計劃、估費／租、恰一次 `simulateTransaction`，輸出 `status=simulated`、`submitted=false`、`signature=null`；不詢問 TTY、不讀取或開啟 signer socket（即使設定 socket）、不呼叫 `sendTransaction`／`getSignatureStatuses`、不寫 preview。
- **唯一送出語法**：原參數加 `--execute --confirm-digest <64 hex>`；單旗標、混用、`--yes`、TTY／stdin／環境授權、舊 v1 digest 或重複選項皆在解析階段拒絕（exit 2）。非 Scope 舊路徑的正式 execute 由受版本審查的 `RealTaskRunner::production_d1_b` 授權（D1 B）；未授權組裝遇完整 execute 回 `ExecutionDisabled`（exit 1、零 signer／送出）。執行流程 `LoadOriginal → ValidateOriginal → Replan → Resimulate → ReadyToSign → 單次 SignMessage → 本地驗簽／凍結 → sendTransaction（只送一次，最多兩次同 bytes 重送）→ getSignatureStatuses`；網路費上限 5,000 lamports、租金上限 10,000,000 lamports；單筆 v0 ≤ 1,232 bytes。
- **D1–D4 邊界**：D1 B 允許主網明示真送出但**預設與 `--simulate-only` 只模擬**；D2 A 移除舊 TTY／單 `--confirm-digest` 流程；D3 A `borrow` 允許既有已抵押 obligation 首次借入新 reserve（不可自動建立新 obligation）；D4 A `repay` 為定額、`--liquidity-base-units` 是最高扣款上限、無 `--all`。
- **Scope 只模擬限制**：只要任一存款／借款／非目標 reserve／新建目標依賴 Scope，該輪用量上限即 `SimulationOnly`。預設與 `--simulate-only` 成功回 `status=simulated`、`submitted=false`、`signature/confirmationDigest/expiresAt/nextAction=null`、`warnings=["SimulationOnly"]`、**不寫 preview**、不開 signer、不送、不查 status；即使持有舊有效非 Scope 確認，`--execute` 重規劃出 Scope（含只有非目標 reserve 依賴 Scope）也必須以 `ExecutionDisabled`（exit 1）在簽名前拒絕且零效果。只支援本倉證據核實的單段 spot／TWAP `OraclePrices`（owner `HFn8Gn…9MF2fWJ`、28,712 bytes、discriminator `598076dd0648b492`）；多段／Switchboard／混配拒絕；價格只取同一最終批次 B 的 Clock，不可用本機時間或舊價。
- **stale／Farm 只模擬擴充（R17–R19，T40–T48）**：只對既有倉、既有單段 Scope reserve、具既有有效已委派抵押 Farm UserState 的四操作，全程 `SimulationOnly`。准入明示 stale：obligation 與目標／非目標**單段 Scope** reserve 的 stale=1 可在同一交易以當輪 B 明確新價逐個刷新（禁同槽無價回退、禁舊價旗標補價），非 Scope stale／Pyth stale 不放行；V2 自動同步目標及非目標既有 delegated 抵押 Farm，`repay`／`borrow` 目標 debt farm 必須為空（一經配置即 `UnsupportedConfiguration` 拒絕）；**首版不做 Init**（UserState 必須已存在且已委派），**不支援獨立 Farm 操作**（無 stake/unstake/claim/reward 指令），不新增 V1 Farm refresh 或拆單。收據以同一次模擬 post 回讀驗 FarmState／UserState／stake 差額與所有 T24 既有收據，B 與 post 差額不符即拒。
- **T39 修正**：真實 SPL Mint base layout 為 82 bytes（mint 身分取自帳戶地址，不從 bytes[0..32]）；`validate_mint_account` 與 fixtures 已改為真 layout，T29 真實 mint bytes 正反例覆蓋。
- **T48 主網無簽模擬實測（僅無簽、僅模擬）**：原錢包／market／obligation／USDC 目標 `withdraw-collateral --collateral-base-units 1000` 與另存 `deposit-collateral --liquidity-base-units 100` 成功（`status=simulated`、exit 0、`submitted=false`、signature/digest/expiresAt/nextAction 全 null、warnings 含 `SimulationOnly`、零 signer/send/status、無 preview、恰一次 simulate；Farm 實際通過）。其餘原案皆 exit 1 完整報告、零 simulate／簽送／preview：`deposit 1000` → `InsufficientAmount`、`repay 1000` → `NoDebt`、`borrow 1000` → `NetValueRemainingTooSmall`。**真簽名／送出／上鏈未證**；D1 B 真送出能力保留於 production constructor 但列為未驗證。舊 T28 錄影是舊引擎 fail-closed 拒絕，不是成功證據。

## 簽名邊界（摘要）

- CLI Host（`kamino-agent`）：不讀金鑰／passphrase、不依賴 OpenSSL、不連 control socket；execute 模式只連 sign socket 做 `GetIdentity`／`SignMessage`。`--signer-socket` 優先於 `KAMINO_SIGNER_SOCKET`，只在 execute 模式解析；路徑須絕對、≤107 bytes、無空白／NUL。
- Signer Host（`kamino-signer`）：`serve --socket --control-socket --key --public-key [--idle-timeout]` 啟動為 `Locked`；`unlock` 只從 `/dev/tty`（關 echo）或繼承 fd 讀 passphrase，經 control socket 送一次，立即 zeroize；`lock`／`status` 查詢控制。金鑰檔須 regular file（非 symlink）、owner 正確、0600、父目錄 0700；使用 OpenSSL EVP Ed25519 加密 PKCS#8；公鑰不符預期即拒絕快取。Idle timeout 預設 300s，explicit lock／idle／SIGTERM／SIGINT／key 檔 inode/mtime/size 改變即 drop `EVP_PKEY` 回 `Locked`；連續解鎖失敗（預設 5 次）冷卻（預設 30s）；socket 目錄 0700／socket 0600／accept 檢查 peer UID；`hardware` provider 未實作且 fail-closed。詳細見 `docs/signing/README.md`、`signer-host.md`、`limits.md`、`key-generation.md`。

## 驗證與證據入口

- **架構／需求／任務／驗收原文（唯讀）**：`plans/20261225T1140Z-position-management/`（requirements R1–R19、architecture §1–§15、tasks T01–T48、amendments、acceptance §1–§9）。T29–T48 隔離離線驗證：`cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`（T48 基線 776 passed／0 failed／4 ignored）、`cargo test --locked --offline --workspace --doc`（209 passed）。本專案無 GitHub CI（依 README）。
- **操作文件**：`README.md`（完整 CLI 語法、D1–D4、`tx-output/v2`、Scope 限制、smoke）；`docs/position-scope.md`（Scope 只模擬、T29 分層重播邊界與 T37 合成劇本）；`docs/position-stale-farm.md`（T40–T48 stale／Farm 支援範圍、安全條件、T47 合成重播與 smoke）；`docs/position-output-migration.md`（v1→v2 遷移、nullable/`missingReasons`、退出碼與交付失敗）；`docs/signing/`（金鑰生成、Signer Host、限制）。
- **測試入口**：`crates/host/cli/tests/`（`position_cli`、`position_modes`、`position_flow`、`position_execute`、`position_replay`、`position_tracking`、`position_endpoint`、`position_scope_cli`、`position_scope_capture`、`position_docs`、`write_acceptance`、`write_wiring`、`write_boundaries`、`signer_boundary_audit`、`mainnet_smoke` 等）；各插件自身的 `tests/`（含 `position_farm_capture`、`position_farm`、`position_batch`、`position_risk`、`position_repay`、`position_codec`、`position_core`、`position_oracle` 等模組測試）；`crates/plugins/terminal/tests/`、`crates/plugins/solana-tx/src/tests.rs`、各 crate 的 `public_surface`／doctest 邊界。
- **離線 fixtures 分區**：
  - 真實公開唯讀採集原件：`fixtures/rpc/position-mainnet/`（T28 歷史）、`fixtures/rpc/position-scope-mainnet/{independent-exploration-capture,scope-types-and-feed-decode,expected-corrected,manifest}.json` 與 `cli/`（T29）、`fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json`（T40，SHA-256 `c2f81165…`）與 summary；原件 hash 由 `position_scope_capture`／`position_farm_capture` 斷言不變。
  - 合成完整 CLI 劇本（明列 `synthetic: true`，不可冒充主網採集或成功）：`fixtures/rpc/position-scope-mainnet/replay/{deposit,withdraw,repay,borrow}.json`（manifest `fixtures/klend/position/scope/cli/manifest.json`，T37）；`fixtures/rpc/position-farm-mainnet/replay/{deposit,withdraw,repay,borrow}.json`（manifest `fixtures/klend/position/scope/farm-cli/manifest.json`，T47；最終 B 帳戶 bytes 取自 T40 raw，探索 getAccountInfo／blockhash／fee／simulate／post 差額為合成回應）。
  - 查詢／欄位目錄契約：`fixtures/positions/contracts/`、`contracts/positions/versions.json`（`portfolio-positions@2026-12-18.1`）、`fixtures/transactions/position-output.json`、`position-digest.json`、`contracts/position/tx-output-v2.schema.json`。
- **主網手動 smoke（opt-in、非 CI／發布門檻）**：`crates/host/cli/tests/mainnet_smoke.rs` 兩個測試皆 `#[ignore]`，只在 `KAMINO_RUN_MAINNET_SMOKE=1` 執行；未設定時只印跳過。預設 `cargo test --locked --workspace --all-targets` 全程離線、不讀真金鑰、不碰 OS keychain、不連網。T47 起 smoke 支援 `KAMINO_SMOKE_OPERATION=deposit|withdraw|repay|borrow` 與金額／`KAMINO_SMOKE_ALL=1`，會明確檢查 simulated／exit0／`submitted=false`／signature,digest,expiresAt,nextAction=null／`SimulationOnly`／preview_files=0／零 signer,send,status／恰一次 simulate；`cargo test` exit 0 本身不是成功證據。
- **文件與測試一致性**：`crates/host/cli/tests/position_docs.rs` 驗證 README／docs 與實際 CLI 契約；`write_boundaries.rs`／`signer_boundary_audit.rs` 驗證 CLI 不讀金鑰、binary 符號與依賴樹邊界。

## 已知限制與文件同步狀態

- 文件已與 `plans/20261225T1140Z-position-management/acceptance.md` §9 T48 同步：`README.md`、`docs/position-scope.md`、`docs/position-stale-farm.md` 均記載主網**無簽模擬**成功（原錢包／market／obligation／USDC 目標 withdraw-collateral 1000 collateral 及另存 deposit-collateral 100 liquidity 成功；deposit 1000 → `InsufficientAmount`、repay 1000 → `NoDebt`、borrow 1000 → `NetValueRemainingTooSmall`；exit0 simulated／exit1 完整報告、零 signer/send/status/preview、恰一次 simulate、Farm 回讀通過），並明示**真簽名／送出／上鏈未證**；T47 合成劇本仍明確標示 `synthetic: true`，不冒充主網成功。
- D1 B 真送出只屬**非 Scope 舊路徑**的受版本審查 production constructor；所有 Scope 或 stale／Farm 受限計劃一律 `SimulationOnly`，舊有效確認重規劃出受限計劃會以 `ExecutionDisabled`（exit 1）拒絕零效果。非 Scope D1 B 真送出的主網簽名／送出／上鏈未驗；主網無簽模擬成功不等於真送出已驗。
- 知識庫工具限制（非專案行為落差）：本倉 `machine!` DSL 不在掃描器內建展開文法內（`machine_tables: 0`）；狀態機合法轉移以各 crate `src/task.rs`／`*_task.rs` 原始碼與上方契約入口為準，branch table 不假造 transition rows。

## 維護方式

在任一 unit 更新後，以 skill 腳本（uv + tree-sitter）對該 unit `--diff` 檢視差異，只重判受影響 rows，填完 `--write --prune`，最後 `--diff` 確認無 missing rows；改動 diagram 後須實際以 `@mermaid-js/mermaid-cli` render。詳細工具與欄位規則見 `engineering-judgement-toolkit/skills/manage-repo-knowledge-base/`。
