# I12 主任獨立驗收紀錄（uniclaviger 跨鏈橋能力）

- Acceptor：董事長辦公廳主任
- Acceptance date：2026-12-28（HKT）
- Accepted version：`main` `1e500f4a35a015d881bb1c396d281691ee35fb73`（PR #135 merge 後）
- Related PRs：計劃包 #112；foundation #113–#118；implementation #119–#120、#122–#130；boundary fix #124；amendments #121、#131；Fix A #132；Fix B #133；I11 #134；驗收文件修正 #135
- Conclusion：**離線獨立驗收 R1–R20 全部通過，可交付（releasable）。** 主網真實簽送／實際到帳／公共 RPC 穩定度／live Fast 額度與 live Iris 行為未證實，列上線後觀察，非 release gate。

## 1 隔離環境

- 使用全新臨時 `HOME`、`XDG_CONFIG_HOME`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`TMPDIR`（`/tmp/accept-bridge-430/...`）；不讀真實用戶設定、真實 signer socket、真實金鑰或 keychain。
- `CARGO_HOME=/Users/tszkinlai/.cargo` 只作離線依賴 cache；`CARGO_NET_OFFLINE=true`，全部 Cargo 命令加 `--locked --offline`；target 為獨立 `/tmp/accept-target-430`。
- 驗收只使用固定 fixtures、scripted EVM/Solana RPC、scripted Iris、注入時鐘／sleeper、fake signer double 及故障注入；無真實私鑰、無真實資金、無 production 資料、無主網交易。
- CLI 手動試用只觸及本機唯讀 routes 與 `http://127.0.0.1:1` 關閉 port 的 quote 失敗路徑，沒有對外網連線。

## 2 命令與實測結果（全部在最終 `main` 1e500f4 執行）

| 命令 | 結果 |
| --- | --- |
| `git rev-parse HEAD` / `git status --short --branch` / `git diff --check` | `1e500f4a35a015d881bb1c396d281691ee35fb73`；`## main...origin/main`；working tree clean、diff check clean |
| `cargo fmt --all -- --check` | PASS（exit 0） |
| `cargo check --locked --offline --workspace --all-targets` | PASS（exit 0；只有既有 warnings） |
| `cargo test --locked --offline --workspace --all-targets` | **154 suites：967 passed / 0 failed / 4 ignored**（exit 0） |
| `cargo test --locked --offline --workspace --doc` | **24 suites：242 passed / 0 failed / 0 ignored**（exit 0） |
| 主任獨立重跑 host targeted suites（bridge_cli/modes/flow/execute/status/resume/endpoint/fault/docs/compatibility、boundaries、signer_boundary_audit、write_boundaries、public_surface、position_docs、position_cli、legacy_write_lock） | **17 suites：96 passed / 0 failed / 0 ignored** |
| `python3 scripts/validate-agent-plugin.py` | PASS（12 skills、manifests、install scripts 全部合規） |
| `python3 scripts/validate_bridge_fixtures.py` | PASS（109 vectors：8 real、101 synthetic；4 routes、19 burn messages、14 proofs、17 records；profiles 不可互換、負向量齊全、無 secrets） |
| `cargo build --locked --offline -p uniclaviger-host --bin uniclaviger` + `otool -L` | CLI 建置成功；CLI binary 未連結 OpenSSL；`uniclaviger-signer` binary 連結 OpenSSL（簽名隔離邊界） |

4 個 ignored：`mainnet_smoke` 2 個（需 opt-in 主網 smoke）、`position_harness` 1 個及 `position_replay` 1 個（由 parent tests 啟動的 child helper，其 parent 均通過）。

### 主任手動 CLI 試用（用戶角度，無真實金鑰）

| 情境 | 實際觀察 | 判定 |
| --- | --- | --- |
| `uniclaviger --version` | 輸出 `uniclaviger 0.1.0` | 通過 |
| `routes --json` / `routes --source ethereum-mainnet --destination solana-mainnet-beta --mode fast` | exit 0；JSON schema 為 `bridge-output/v1`、command routes、stepResult completed、submitted false；text 顯示 route/mode/step；不需 signer | 通過 |
| 同鏈 route、金額 `10000000.000001`、零地址 payer、`--yes`、`--network mainnet-beta`、`--rpc-url` | 全部 exit 2，只有固定錯誤寫 stderr（unsupported route / invalid USDC amount / invalid payer address / unsupported confirmation option / unsupported option），stdout 無 report、無回顯敏感輸入 | 通過 |
| `quote ... --ethereum-rpc-url http://127.0.0.1:1 --iris-url http://127.0.0.1:1 --json` | exit 0 的部分結果；protocolFee known 0，未知的 approve/source/destination 費用為 `unknown` 原因而非 0；列出 7 項 null missingReasons；warnings 含 public RPC 可見地址與交易意圖；輸出不含 endpoint URL | 通過 |
| `--help` / `routes --help` | 皆 exit 0；routes help 顯示橋接命令語法與選項 | 通過 |
| 舊命令 `view --json`（fresh store） | exit 0，schema 仍 `cli-output/v1`，bounding/unbound 狀態正常 | 通過 |

### 驗收期間發現並修正的文件問題

- `docs/bridge.md` 發現一處重複且語病句子（「unlocking one slot never authorizes the other, and Unlocking one slot never authorizes the other no matter which slot is opened;」）；主任已即時要求軟件開發司 doc-only 修正（PR #135，commit c8c9436），重跑 `bridge_docs` 5/5，並在最終 commit 1e500f4 重跑 fmt／workspace all-targets（967 passed）及 doc（242 passed）全綠。

## 3 R1–R20 逐條判定

| R | 判定 | 主要證據（主任獨立重跑／實測） | 備註／限制 |
| --- | --- | --- | --- |
| R1 | 通過 | `bridge_flow` 2、`bridge_execute` 12、`bridge_fault` 7、`bridge_compatibility` 5、`solana_cctp_event_account` 2、`host-signer event_account` 3、`bridge_machine` 12；fixtures 四路線 Std/Fast、兩端 tx identity、fee/net 回報；`routes` 手動實測 | Solana→EVM 真實 execute 以 Fix A ephemeral event-account capability 覆蓋；主網真實到帳未證 |
| R2 | 通過 | `bridge_endpoint` 4、`bridge_cli` 3、`bridge_compatibility` 5、`validate_bridge_fixtures`；手動同鏈 route、`--network`、`--rpc-url` 均 exit 2 | 首個非空無效即拒、不 fallback、Solana 設定不參與 EVM |
| R3 | 通過 | `bridge_data` 12、`bridge_cli` 3；手動 10,000,000.000001 USDC exit 2 | 零／負／超精度／超上限／截斷／拆單拒絕，上限本身可過 |
| R4 | 通過 | `bridge_data` 12、`solana_cctp_ata` 5、`evm_profile` 5、`bridge_cli` 3；手動零地址 payer exit 2 | ATA 不存在 burn 前停止、不代建 |
| R5 | 通過 | `cctp` 13、`evm` 42、`bridge_compatibility` 5、`bridge_fault` 7 | 餘額／鏈費／租金不足、pause/freeze、未知關鍵資料標 unknown 並停止 |
| R6 | 通過 | `cctp_quote` 3、`bridge_data` 12、手動 quote 部分結果 | 未知費用不填零、列時間／單位／approve 成本、public RPC 揭露 |
| R7 | 通過 | `bridge_modes` 4、`cctp_quote` 3、`bridge_flow` 2 | 預設 Standard、Fast 額度／降速與費用上限、提交後實際模式並列、不重燒 |
| R8 | 通過 | `bridge_modes` 4、`bridge_cli` 3、`bridge_execute` 12、`bridge_machine` 12、`bridge_store` 13 | 預設 simulate-only、零 signer/sign/send、無有效 digest 禁執行 |
| R9 | 通過 | `bridge_machine` 12、`bridge_execute` 12、`bridge_store` 13、`bridge_resume` 4、`signer_protocol_data` 8 | digest/TTL/300s/重用、併發一次 claim、Fix B pointer CAS、`--yes`/stdin/env 拒 |
| R10 | 通過 | `signer_protocol_data` 8、`signer_client` 15、`openssl-signer event_account` 2、`host-signer event_account` 3、`e2e` 7、`engine` 7、`signer_boundary_audit` 5、`boundaries` 13；`otool` 實測 | 雙 slot 隔離、v1 保留、無秘密輸出、CLI 不連 OpenSSL；ephemeral event key 只在 signer memory |
| R11 | 通過 | `evm_allowance` 7、`bridge_execute` 12 | 今回只批所需額度、不無限 allowance、只顯示殘留授權與風險、不自動 revoke |
| R12 | 通過 | `bridge_store` 13、`bridge_fault` 7、`bridge_execute` 12、`bridge_resume` 4 | 廣播前可識別、廣播後公開 tx identity、unknown 禁止自動再 burn |
| R13 | 通過 | `bridge_status` 4、`bridge_resume` 4、`bridge_fault` 7、`iris_attestation` 3 | 無 signer／原 session 可區分全狀態、逾時限流保留 last-known |
| R14 | 通過 | `cctp_message` 4、`iris_attestation` 3、`solana_cctp_instruction` 4、`evm_receipt` 6、`bridge_execute` 12 | domain/asset/amount/recipient/message binding、替他筆證明拒絕、無效簽章證明在 receive 前重模擬被擋 |
| R15 | 通過 | `bridge_fault` 7、`bridge_execute` 12、`bridge_resume` 4、`host-signer event_account` 3 | burn 後中斷、Iris 等待、Fast 過期、目的鏈缺 gas、領取斷線；全程一次有效 burn、same-bytes 重送 |
| R16 | 通過 | `bridge_status` 4、`bridge_resume` 4、`bridge_compatibility` 5、`bridge_fault` 7 | 第三方已領取不再送、只有已消耗缺入帳證據顯示待核對、管制阻塞提供人工指引、不承諾退款 |
| R17 | 通過 | `validate-agent-plugin.py`（12 skills 全合規）、`bridge_cli` 3、`bridge_docs` 5、`bridge_compatibility` 5、手動 `routes --help` | 六項 bridge skills 獨立入口、只讀／寫入／停止點、不索取秘密；既有 Kamino skills 保留 |
| R18 | 通過 | `bridge_cli` 3、`bridge_docs` 5、`bridge_compatibility` 5、schema/fixture、手動 routes/quote/exit 2 實測 | `bridge-output/v1` 獨立於 `tx-output/v2`；精確十進位、null 原因、submitted 三態、exit 0/1/2 |
| R19 | 通過 | `bridge_status` 4、`bridge_resume` 4、`bridge_store` 13、`bridge_fault` 7 | 無本機 preview／signer 鎖定／原 session 查詢續辦；多候選須指定；不重做 approve/burn、不自動簽送 |
| R20 | 通過 | `bridge_compatibility` 5、`boundaries` 13、`public_surface` 1、`write_boundaries` 3、`signer_boundary_audit` 5、`position_docs` 7、`position_cli` 16、`legacy_write_lock` 1；workspace all-targets 全部舊 suites 通過；手動 `view --json` 舊 schema 不變 | 舊綁定／查詢／四倉位／signer 鎖定／`tx-output/v2` 不變；未證實事項已列 |

## 4 問題與修復歷程

1. I09 完成後發現兩項功能缺口：(a) CCTP V2 Solana burn 需要 ephemeral messageTransmitter event-account 簽章，但 Signer Host 只有單一 Solana slot，Solana→EVM execute 安全 fail-closed；(b) Bridge record CAS 阻止在已持久化 simulated step 上以新 digest 重模擬。已交架構設計司裁決（amendments.md 已記）：(a) Signer Host 記憶體內一次性 Allocate/Sign/RetireEventAccount capability，private key 不出 signer、handle 綁 transfer/step/chain/digest、主 slot 分離；(b) preview 以 digest immutable、每次重模擬建新 preview、record 以 expected record_revision CAS 更新 current_preview_digest pointer、已 claim/signed/broadcast/unknown 不可取代。其後 Fix A PR #132、Fix B PR #133 實作並由主任獨立重跑通過。
2. Fix A review 時主任跑完整 workspace all-targets 發現 I09 遺留的 `uniclaviger-host --test public_surface` 失敗（host bridge 公開面未入凍結 allowlist）；已在 PR #132 以顯式 additive allowlist 修正並重跑完整 workspace 全綠。
3. I12 驗收時發現 `docs/bridge.md` 一處重複語病句子；已由 doc-only PR #135 修正，最終 commit 重跑 fmt／all-targets／doc 全綠。

## 5 未證實事項與限制（誠實列出）

- **未證實（上線後觀察，非 release gate）**：主網真實簽名／廣播／上鏈收據；目的鏈實際入帳、到帳時間與跨鏈完成；live Fast 額度；真實鏈費；公共 RPC 可用率、限流與穩定性；live Iris attestation 行為。驗收只證明離線 fixture／scripted transport／fake signer 下完整流程與拒絕矩陣。
- 4 個 ignored tests：2 個 opt-in mainnet smoke（未跑）、2 個 child helper（由 parent tests 啟動，parent 已通過）。
- **知識庫 generated branch maps 未完全更新**：root AGENTS.md、docs/knowledge-base-index.md、docs/development.md、docs/agent-plugin.md、terminal AGENTS.md 手寫內容已同步，但 generated branch tables 在 data/shared、task-contract、terminal（278 pending）、signer-client、openssl-signer、store、host/signer、host/cli 仍 stale，bridge-transfer、cctp、evm、solana-cctp 缺新檔；已在 root AGENTS.md 與 knowledge-base-index 誠實標示。此為文件維護 debt，不影響功能驗收；建議另開 `manage-repo-knowledge-base` pass 清理。
- 未使用真實金鑰、seed phrase、passphrase、OS keychain 或真資金；未進行任何主網交易。本次無前端介面，故無視覺檢驗。

## 6 最終判定

`main` `1e500f4a35a015d881bb1c396d281691ee35fb73` 在隔離離線環境逐條通過 R1–R20；workspace all-targets 154 suites 967 passed / 0 failed / 4 ignored，doc 242 passed，fmt／check／boundaries／signer 隔離／輸出契約均綠。**可交付（releasable）**；主網真實操作由持有人日後在明確確認下自行決定，未證實事項如上。
