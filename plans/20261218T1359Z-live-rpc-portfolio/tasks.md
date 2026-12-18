# 工程任務

T1 先完成共用宣告與新 crate 骨架並推上共用 base；T2、T3 可並行；T4 依賴 T1–T3；T5 依賴 T4（同改 host 檔案，依序進行）。

## T1　共用宣告與 RPC 插件骨架

- Requirements: 裁決 2、3、4、6、7
- Contract: yes
- Contract outputs: 下述型別、埠與任務宣告，及根 manifest 依賴
- Depends on: none
- Files: 根 `Cargo.toml`、`Cargo.lock`、`crates/data/shared/**`、`crates/components/task-contract/**`、`crates/plugins/klend/**`（只改來源埠宣告與使現有測試編譯）、`crates/plugins/rpc/**`（新 crate：宣告與骨架）
- 內容:
  - `data/shared`: `ChainAccount { address: AccountId, owner: AccountId, data: Vec<u8>, slot: Option<Slot> }`、`AccountFilter { offset: u64, value: Vec<u8> }`。
  - `klend`: `KlendAccountSource` 改用 `AccountScanQuery { program_id: AccountId, filters: Vec<AccountFilter>, cursor: Option<String> }`；`ScanPage` 各終態帶 `context_slot: Option<Slot>`；`get_account` 回 `ChainAccount`；更新腳本替身與既有測試使全套通過（KLend 過濾器建立留待 T3 實作，T1 只需編譯與契約可用）。
  - `task-contract`: 新增 `TaskKind::CallRpc`。
  - `plugins/rpc`: 宣告 `rpc_exchange_flow`（`machine!`，含逾時外所有終態結果類）、`RpcTransport`（POST url+body → status+body 或 Timeout/ConnectionFailed）、`RpcCallRequest`、`RpcQuery`、`RpcCallOutcome`、結果類別與公開面 compile_fail 測試；實作可為骨架但宣告與型別可匯入。
  - 根 `Cargo.toml`: 加入阻塞式 HTTP 客戶端（含 TLS）workspace 依賴（二選一：`ureq` 或 `reqwest` blocking，於本任務定案並鎖定），並列入新 crate。
- Done when: 新宣告可從 crate 外匯入；`compile_fail` 驗證內部不外洩；既有測試全部通過。
- Verify: `cargo fmt --all -- --check && cargo check --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## T2　RPC 交換插件

- Requirements: 裁決 2、3、4、7
- Contract: no
- Contract inputs: T1 的 `rpc_exchange_flow`、`RpcTransport`、`RpcCallRequest`、`ChainAccount`
- Depends on: T1
- Files: `crates/plugins/rpc/**`
- 內容: 實作 JSON-RPC 2.0 編碼／解析、base64 帳戶解碼、context slot 抽取、HTTP 狀態／JSON-RPC 錯誤／供應商截斷與限流到 `StopReason` 的映射（`LimitReached`、`Interrupted` 對應 `PaginationInterrupted`、`Timeout`、`Rejected`、`SourceFailed`、`Unsupported`）、游標與重複游標分類；任務狀態機推進。純函數不得讀時鐘、不得重試或等待。
- Done when: 純函數窮舉、擷取回放、故障注入（逾時、429、JSON-RPC 錯誤、截斷、壞 base64、缺 slot）、契約測試與有界窮舉全過。
- Verify: `cargo test --locked -p kamino-agent-plugin-rpc`

## T3　KLend 帳戶查詢與空集合證據

- Requirements: 裁決 2、3、6
- Contract: no
- Contract inputs: T1 的來源埠、`AccountFilter`、`ChainAccount`
- Depends on: T1
- Files: `crates/plugins/klend/**`
- 內容: 以 layout 私有 offset 64 與錢包位址建立 owner memcmp filter 查詢（游標帶入下一頁）；成功完整且帶 context slot 的零筆結果在 slot 範圍留下證據（已證空集合）；截斷、逾時、失敗或缺 slot 產生缺口；維持既有解碼、換算與核對。更新測試與 fixtures。
- Done when: 過濾查詢內容、slot 證據、空集合與失敗區分均有手寫期望值測試。
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

## T4　Host 真實組裝、mainnet 設定與排程

- Requirements: 裁決 1、5、6、7
- Contract: no
- Contract inputs: T1–T3 的全部宣告
- Depends on: T1、T2、T3
- Files: `crates/host/cli/**`
- 內容: 真實 HTTP 客戶端實作 RPC 傳輸埠；Host 轉接把 RPC 回答按值交成 KLend 來源宣告；主機設定只映射 mainnet-beta 端點（可由環境／參數設定），其他網路回報不支援、不默換主網；Host runner 在狀態表外執行有界的逾時、重試、退避，重新派發任務並回報最終結果類；`main.rs` 組裝真實來源並保留離線 runner 供測試；補 Host 順序、傳值、重試與網路不支援測試及擷取回放端到端測試（不連網）。
- Done when: 狀態機無等待／重試狀態；重試次數與順序、逆序生命週期、值傳遞由腳本替身驗證；主網以外不支援。
- Verify: `cargo test --locked -p kamino-agent-host`

## T5　Portfolio API 與 metrics 真實 HTTP 來源

- Requirements: 裁決 1、6、7
- Contract: no
- Contract inputs: T4 的 HTTP 客戶端與主機組裝
- Depends on: T4
- Files: `crates/plugins/portfolio/**`、`crates/plugins/metrics/**`、`crates/host/cli/**`
- 內容: 將 Portfolio API 七區段與提款單、以及補讀指標 HTTP 端點接上真實 HTTP 傳輸（以注入埠表達）；只支援主網，其他網路回報不支援；以擷取回放與故障注入測試，不連網；更新 README。
- Done when: 兩插件與主機組裝測試全過，離線回放涵蓋成功、部分、錯誤與不支援網路。
- Verify: `cargo test --locked -p kamino-agent-plugin-portfolio -p kamino-agent-plugin-metrics -p kamino-agent-host && cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## 驗證深度

每個任務在整合樹上重跑自己的 Verify 與工作區閘門；所有時間與網路均以可控時鐘、腳本替身與擷取資料代替，不在測試中連網。
