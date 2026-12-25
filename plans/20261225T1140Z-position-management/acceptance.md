# T20 主任獨立驗收記錄

- 驗收者：董事長辦公廳主任
- 驗收日期：2026-12-25（HKT，T20）；2026-12-26（HKT，T28 最後補驗）
- 驗收版本：`main` `7a23cc14ba609b9e78020292ff5f8e0d4a1a0882`（PR #65 合併後，T20）；`main` `2789d4e7c7baf10b894e1e2108b71ee7ff2f77c0`（PR #75 合併後，T28）
- 相關 PR：#61（T17 follow-up）、#62（T17）、#63（T18）、#64（T17/T18 production executor follow-up）、#65（T19）、#73（T26 audit follow-up）、#74（T27 正式接線）、#75（T28 真實向量）
- 結論：**離線驗收 R1–R16 全部通過，可發布。** 可選主網手動 smoke 已作觀察（見 §7）；真實主網成功模擬仍未證明（真倉被具名拒絕），沒有真實金鑰、真實 keychain、真實簽名或真實送出測試。

## 1. 隔離環境

- 以 macOS `sandbox-exec` 執行驗收腳本：`deny network*`，只允許 loopback `localhost` TCP 與 local Unix socket（fake signer／fake RPC 測試需要）；外部 IP 連線被拒。
- 全新臨時 `HOME`、`XDG_CONFIG_HOME`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`TMPDIR`；不讀真實使用者設定、真實 signer socket、真實金鑰或 keychain。
- `CARGO_HOME=/Users/tszkinlai/.cargo`（只作離線依賴快取）、`RUSTUP_HOME=/Users/tszkinlai/.rustup`、`CARGO_NET_OFFLINE=true`；全部 Cargo 命令使用 `--locked --offline`。
- 測試 signer 金鑰由 fake signer server 執行時在暫存目錄動態產生；主網 RPC 全部由 scripted／recording transport 取代。

## 2. 命令與結果

以下命令全部在 `main` `7a23cc14ba609b9e78020292ff5f8e0d4a1a0882` 執行，退出碼皆為 0（除個別 `#[ignore]` 測試由 Cargo 回報 ignored）：

| 命令 | 結果 |
| --- | --- |
| `git rev-parse HEAD` / `git status --short --branch` / `git diff --check` | `7a23cc14ba609b9e78020292ff5f8e0d4a1a0882`；`## main...origin/main`；diff check clean |
| `cargo fmt --all -- --check` | PASS（exit 0） |
| `cargo check --locked --offline --workspace --all-targets` | PASS（exit 0；只出現既有 dead_code 警告） |
| `cargo test --locked --offline --workspace --all-targets` | **621 passed / 0 failed / 4 ignored** |
| `cargo test --locked --offline --workspace --doc` | **207 passed / 0 failed / 0 ignored** |
| `cargo test --locked --offline -p kamino-agent-host --test boundaries --test public_surface --test write_boundaries --test signer_boundary_audit` | **17 passed / 0 failed** |
| `cargo test --locked --offline -p kamino-agent-host --test acceptance --test wiring --test contract_suite --test write_acceptance --test write_wiring` | **44 passed / 0 failed** |
| `cargo test --locked --offline -p kamino-agent-host --test position_modes --test position_cli --test position_execute --test position_replay --test position_tracking` | **48 passed / 0 failed / 1 ignored**（child helper） |
| `cargo tree --locked --offline -p kamino-agent-host --edges normal` | PASS；host 依賴樹無 signer-client／OpenSSL／金鑰／control 相依 |

Full workspace 的 4 個 ignored：`mainnet_smoke.rs` 兩個需要 `KAMINO_RUN_MAINNET_SMOKE=1` 的主網 smoke，以及 `position_replay.rs`、`write_acceptance.rs` 兩個由父程序測試主動 spawn 的 child helper。父測試全部通過。

另核對 `boundaries` 9/9、`acceptance` 22/22、`wiring` 8/8、`contract_suite` 6/6、`write_acceptance` 5/5、`write_wiring` 3/3、`legacy_write_lock` 3/3、`position_flow` 9/9、`position_endpoint` 4/4、`position_rpc` 9/9、`position_codec` 9/9、`preview_store` 10/10、`position_machine` 13/13、`position_core` 4/4、`position_deposit` 4/4、`position_withdraw` 2/2、`position_repay` 4/4、`position_borrow` 2/2、`position_docs` 4/4、`write_projection` 10/10、`signer_client` 8/8（另 doc 4/4）、`write_boundaries` 3/3、`signer_boundary_audit` 4/4 全部通過。

## 3. C0–C4 紀錄核對

T17 PR #62 的五個獨立 commit 均在目前 `main` 歷史中，且依序為 C0→C4，未被 squash：

- C0 `b62b2bcbe509b5e56ed40426c00c6a205b386aaf`：position grammar／endpoint／Host entry（execute 仍鎖住）
- C1 `e4f66b54f97f648d99a8df7097f737348a74758d`：登記 deposit
- C2 `61d2e031e927043faf7a45d3a9c66f0ba4807a49`：加 withdraw
- C3 `ea3a52d782c68a5781ca35171df1d763d1f1875b`：加 repay
- C4 `d051d7c869b003430236d51041a61516c6a5f658`：加 borrow；workspace all-targets 582 passed / 0 failed / 3 ignored

主任已逐次 review 並獨立重跑 T17 階段測試（position_cli 9/9、position_modes 6/6 等）。T18/T17 production executor follow-up PR #64 接上 D1 B production 建構子後，主任亦獨立重跑 position_execute 15/15、position_modes 7/7。

## 4. R1–R16 逐條判定

| R | 判定 | 命令／證據（fixtures 與輸入） | 實際與缺口 |
| --- | --- | --- | --- |
| R1 | 通過 | `position_core` 4/4、`position_cli` 9/9、`position_flow` 9/9；`fixtures/klend/position/common.json`、`fixtures/klend/collateral/{existing-7u3,existing-btu,no-obligation-7u3}.json`；明示 wallet／binding、既有／零倉／多倉／明示錯倉 | 選倉、owner／market 核對、binding 不變覆蓋；無未解缺口 |
| R2 | 通過 | `position_deposit` 4/4、`position_cli` deposit C1 案例；`fixtures/klend/position/{deposit,layout,common}.json`、`fixtures/klend/collateral/{pda-vectors,rounding-vectors,user-metadata}.json` | 既有／零倉、PDA、建戶、租金、實扣與 cToken 取整均通過；0 產出／餘額不足拒絕覆蓋 |
| R3 | 通過 | `position_withdraw` 2/2、`position_cli` withdraw C2 案例；`fixtures/klend/position/{withdraw,risk}.json` | 部分提取、`--all` 不縮量、關倉警告、健康／LTV、超額等覆蓋；`stale_oracle` 由 T14 K 向量覆蓋，未在 Host CLI 層重複注入（已記錄） |
| R4 | 通過 | `position_repay` 4/4、`position_cli` repay C3 案例；`fixtures/klend/position/repay.json` | 定額還款、餘債、罰金／取整、超償、無債、無額外借款指令均覆蓋；`repay --all` 被拒 |
| R5 | 通過 | `position_borrow` 2/2、`position_cli` borrow C4 案例；`fixtures/klend/position/borrow.json` | 首借新 reserve／追加、淨收 N、協議費、LTV／風險、上限拒絕覆蓋；9 個 borrow context／observation／bounds 拒絕由 T16 K 向量覆蓋，未在 CLI 層重複注入（已記錄） |
| R6 | 通過 | `position_data`、`terminal/tests/position_cli`、`position_modes` 7/7；合法域與資金不足分測 | 1、>2^53、上界、缺量、0、負數、小數、指數、u64::MAX、溢位、錯單位、互斥旗標全部覆蓋 |
| R7 | 通過 | `legacy_write_lock` 3/3、`position_flow` 9/9、`position_cli` 9/9、`position_modes` 7/7；scripted RPC + fake signer | 預設／`--simulate-only` × TTY／管線 × text／JSON × 無 signer socket 均回 simulated、submitted=false、無簽章；signer 連線／prompt／send／status 計數為 0 |
| R8 | 通過 | `position_modes` 7/7、`position_execute` 15/15；離線 CLI 矩陣與 fake signer | 未齊／混用 `--execute --confirm-digest` 解析 exit 2；未授權 Host 組裝 execute exit 1 且零簽送；production D1 B constructor 才 ExplicitlyAuthorized，無 URL／env／HostConfig 提升 |
| R9 | 通過 | `position_endpoint` 4/4、`position_rpc` 9/9、`acceptance` 22/22、`wiring` 8/8 | `--rpc-url` > `KAMINO_RPC_URL` > 預設，trim／空白跳過／首個非空無效不降級；單一 URL 全程讀取／模擬／送出／查狀態；查詢與 binding 原行為不變 |
| R10 | 通過 | `position_codec` 9/9、`position_rpc` 9/9、`position_cli` 9/9；`fixtures/rpc`、`fixtures/transactions/position-wire.json` | 獨立解碼完整 v0 message／交易；blockhash、confirmed、sigVerify=false、replaceRecentBlockhash=false 與缺欄注入均覆蓋 |
| R11 | 通過 | `preview_store` 10/10、`position_machine` 13/13、`position_replay` 6 passed + 1 ignored child；`fixtures/transactions/position-digest.json` | 300000 ms TTL、屆滿與倒時拒絕、逐欄變造、consumed replay、兩程序同 temp root 競爭恰一贏家；child helper 由父測試 spawn 通過 |
| R12 | 通過 | `position_execute` 15/15、`signer_client` 8/8 + doc 4/4、`write_boundaries` 3/3；fake signer | 重驗／重規劃／重模擬、簽前換 hash、逐 byte message 同一性、本地驗簽、費用／租金／身份／錯簽拒絕全部覆蓋；零真實 keychain／金鑰 |
| R13 | 通過 | `position_tracking` 11/11、`position_replay` 6 passed；scripted RPC | 簽前／簽後 blockhash 過期、timeout、duplicate、wrong signature、重送 0–2 次同 bytes、processed 只查不重送、confirmed／finalized 且 err=null 才算成交、unknown 保留簽章；全部通過 |
| R14 | 通過 | `position_core` 4/4、`position_deposit` 4/4、`position_withdraw` 2/2、`position_repay` 4/4、`position_borrow` 2/2、`position_codec` 9/9；各負例 fixture | stale、emergency、缺價、farm／extension、超交易大小、未支援操作均明確拒絕且零簽送；無跳過 refresh／拆分／改用他倉 |
| R15 | 通過 | `write_projection` 10/10、`position_cli` 9/9、`position_execute` 15/15、`position_docs` 4/4、`signer_boundary_audit` 4/4；`contracts/position/tx-output-v2.schema.json`、`fixtures/transactions/position-output.json` | 文字／JSON 同義、schema／exit code truth table、錯誤與下一步、敏感值掃描、文件與實際 CLI 一致性全部通過 |
| R16 | 通過 | 上述全部命令＋隔離環境；`cargo test --workspace --all-targets` 621 passed；`position_docs`／`signer_boundary_audit`／`write_boundaries` 通過 | 外部 IP 連線被 sandbox 拒絕；全程只用 loopback／Unix socket fake；無真實金鑰、無 keychain、無真簽、無真送；主網 smoke 保持 ignored／未執行（可選，不阻擋） |

## 5. 未證與可選缺口

- 兩個主網 smoke 未執行：依 T19/T20 規定須人工設定 `KAMINO_RUN_MAINNET_SMOKE=1`，且只作觀察、不納入 CI／發布門檻。本次離線驗收不執行，不宣稱主網 RPC 或真實鏈上狀態已驗證。
- 沒有真實主網簽名／送出測試：D1 B 已批准明示 `--execute --confirm-digest` 可主網送出，但本次驗收只在隔離 fake signer／fake RPC 下證明完整流程與拒絕矩陣；真金鑰實機操作留待持有人手動執行。
- 主任觀察到的 pre-existing `kamino-agent-host-signer --test engine` flake（開發司首次 full workspace 曾見 `key_file_change_and_public_key_mismatch_lock_the_cache` 一次失敗，重跑及本次驗收均通過）不在本計劃改動範圍；記錄為 residual，不影響 T20 判定。
- T17/T18 已知範圍取捨：`withdraw` stale_oracle 與 9 個 borrow context／observation／bounds 拒絕由 K／T13–T16 插件向量覆蓋，未在 Host CLI 層重複注入；`position_cases/deposit.rs` helper 受 `#[rustfmt::skip]` 影響但不改行為。
- D1 按董事長 2026-12-25 批准為 **D1 B**（明示 `--execute --confirm-digest` 可主網送出，預設只模擬），不是 D1 A「主網僅模擬」。

## 6. 最終判定

R1–R16 離線驗收全部通過；版本 `7a23cc14ba609b9e78020292ff5f8e0d4a1a0882`、621 個 workspace 測試與 207 個 doc 測試全綠；外連、真簽、真送計數為 0（隔離 fake 環境內）。**可發布**；可選主網手動 smoke 與真實主網交易日後由持有人自行決定是否執行。

## 7. T28 真實向量與主任最後補驗（2026-12-26 HKT）

- 驗收版本：`main` `2789d4e7c7baf10b894e1e2108b71ee7ff2f77c0`（PR #75 合併後；包含 PR #73 T26 audit follow-up、#74 T27 正式接線、#75 T28 真實向量）。
- 隔離禁外網環境重跑（macOS `sandbox-exec` `deny network*`，只允許 loopback／Unix socket；全新臨時 `HOME`、`XDG_*`、`TMPDIR`；`CARGO_NET_OFFLINE=true`；全部 `--locked --offline`）：
  - `cargo fmt --all -- --check`：PASS。
  - `cargo check --locked --offline --workspace --all-targets`：PASS。
  - `cargo test --locked --offline --workspace --all-targets`：**667 passed / 0 failed / 4 ignored**。
  - `cargo test --locked --offline --workspace --doc`：**207 passed / 0 failed**。
- 公開主網唯讀向量（`fixtures/rpc/position-mainnet/`）：四個真實序列（deposit／withdraw／repay／borrow 各 12 次 JSON-RPC exchanges，公開錢包／market／obligation／reserve、公開帳戶 base64 bytes、recorded slots、地址順序、expectedOutput）由同一正式 T27 Host／KlendPlannerAdapter 離線重播；輸出與 recorded expectedOutput 完全相等。四條真倉均在 planning／模擬前因 reserve `D6q6…` 帶未支援 Scope oracle 被具名拒絕 `UnsupportedConfiguration`，標 `incomplete_simulation`、exit 1、`simulateTransaction`／signer／send／status 各 0 次、無 preview 落盤；未偽造成功。T27 完整可行離線向量則證明每條成功路徑恰 1 次 `simulateTransaction`、0 次 signer／send／status。
- 可選主網手動 smoke（`KAMINO_RUN_MAINNET_SMOKE=1`，只讀／不簽／不送，非發布門檻；乾淨臨時 HOME／XDG／TMPDIR）：查詢 smoke 通過；四命令 simulation smoke 在主任本次觀察中 deposit／withdraw／repay 各經 12 次唯讀 RPC 後 `UnsupportedConfiguration` 拒絕、零 simulate／signer／send／status；borrow 該次在 `getGenesisHash` 後回 `SnapshotIncomplete`（公開 RPC 觀察／限流，非簽送），零 simulate／signer／send／status。未成功主網模擬；與開發司分開手動觀察四個皆 12 次拒絕的結果一致（差別為公開 RPC 臨場回應）。
- 已知限制與 residual：真實主網成功模擬仍未證明，因真倉 Scope oracle 未支援而正確 fail-closed；沒有真實金鑰／簽名／送出；主網成功模擬與真實交易留待持有人另案決定或擴充 Scope oracle 支援。T26 follow-up #73 保留 underscore `secret_key`／`private_key` 敏感輸出專項測試缺口，列作 residual，不影響本次 T28 判定。
- T28 補驗判定：R1–R16 在更新版本仍全部通過；真實唯讀錄製與離線回歸、局部反例、隔離 gates 全綠；真主網不適用情境具名拒絕且未宣稱成功。**可發布（fail-closed，主網成功模擬未證）。**
