# task-contract

`kamino-agent-component-task-contract` 只宣告元件層共用抽象任務、寫入授權與結果分類型別；不含執行期判斷輔助函式。它依賴 `kernel` 與 `data`，供 components 的 binding/query/reconcile 等 crate 共用宣告。

## 入口與契約

- `src/contracts.rs` 定義 task descriptor、write authority 與結果相關宣告。
- 本 crate 沒有可掃描的函式分支（工具輸出 `branches: 0`）；對外契約是型別宣告本身，並由各 component crate 的 compile_fail doctest 與邊界測試約束。


<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |

## Selection paths

<!-- no scanned branches in this unit -->

<!-- branch-map: {"version":1,"mode":"5b86b8c144ffe749e7b87c3b","ignored":[],"rows":{}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
