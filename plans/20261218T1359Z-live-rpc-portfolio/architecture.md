# 設計摘要

## 四元

| 四元 | 內容 | 狀態 |
| --- | --- | --- |
| 物件 | 端點設定、帳戶過濾查詢（program id、filters、游標）、原始鏈上帳戶、HTTP 請求和回應 | 純資料 |
| 操作 | 私有純函數：組 JSON-RPC 請求、錯誤碼／截斷映射、base64 解碼、抽 context slot、游標分類、Portfolio 欄位對照 | 無狀態 |
| 任務 | RPC 交換任務（新插件）、KLend／Portfolio／metrics 讀取任務（換注入來源） | 只持本次進度；逾時重試不進任務或 Host 狀態表 |
| 行動者 | Host：設定、單一時鐘、排程逾時重試、組裝與逆序釋放 | 按既有 `machine!` 表推進，排程在表外 |

## 五層

| 層 | 內容 | 不可出現 |
| --- | --- | --- |
| kernel | 不改 | 業務名詞、狀態集 |
| data | 新增純資料形狀：`ChainAccount { address, owner, data, slot }`、`AccountFilter { offset, value }`；其餘重用 | 行為、HTTP 客戶端型別、網址 |
| components | 不改；空且完整（帶 slot）＝已證空集合；失敗或截斷不可變成空 | RPC、method、offset、port、端點、重試 |
| plugins | 新 `plugin-rpc`：通用 JSON-RPC 交換任務（`rpc_exchange_flow`）＋注入傳輸埠 `RpcTransport`；`klend` 插件保留 layout offset 64 與過濾建立、解碼、換算；`portfolio`、`metrics` 用各自注入傳輸埠；插件互不命名 | Host 或其他插件的實作、完整性判定、排程狀態 |
| host | 只 mainnet 端點設定、真實 HTTP 客戶端組裝、Host runner 表外逾時重試退避、把 RPC 回答按值轉成 klend 來源宣告、逆序生命週期 | 業務規則、layout offset、狀態機中的等待／重試、默換主網 |

## 共用宣告

- `data/shared`: `ChainAccount`、`AccountFilter`。
- `plugins/klend`: 來源查詢改為 `AccountScanQuery { program_id, filters, cursor }` 加 `owner` 過濾（由 klend 插件以私有 offset 建立 filter）；`ScanPage` 各終態帶 `context_slot: Option<Slot>`；`get_account` 回傳 `ChainAccount` 並帶 slot。
- `plugins/rpc`: 任務輸入 `RpcCallRequest`（url、`RpcQuery`）；`RpcQuery::ProgramAccounts { program_id, filters, data_slice, cursor }`、`RpcQuery::AccountInfo { address }`；回答 `RpcCallOutcome { result_class, context_slot, accounts, next_cursor, stop_reason }`。
- `task-contract`: `TaskKind::CallRpc`（唯讀）。
- 根 `Cargo.toml`: 加入選定的阻塞式 HTTP 客戶端（含 TLS）與新 crate 路徑；只有 T1 修改根 manifest 與 lockfile。

## 判定

- 只有「成功、完整、帶 context slot」的過濾掃描才是空集合；節點錯誤、限流、截斷、缺 slot 皆為缺口，永不變成空。
- 逾時、重試、退避由 Host 排程參數執行並重新派發任務，不進任何狀態機。
- 網路設定只映射 mainnet-beta；devnet/testnet 回報 `Unsupported`。
- 真實 HTTP 客戶端由 Host 提供，介面以注入埠表達；測試用腳本替身、擷取回放與故障注入。
