# Amendments — 20261228T1258Z-cross-chain-bridge

## 2026-12-28T13:40:43Z — 架構設計司司長（主任彙總）

- **Changed**：WriteAuthority 重用裁決與 boundary test 契約澄清（architecture.md 補充，不改原批准內容）：WriteAuthority 代表 Host 授予的效果能力，不按 plugin 或 task 名稱複製。橋接 task 可重用既有 `SignExactDigest` 與 `ExternalTransactionBroadcast`，前提是仍經同一 CLI Host、同一 signer-client、同一 Signer Host 入口及同一 frozen-bytes submit contract。boundary test 改為 authority 到合法 task 名稱的完整 allowlist 驗證，並拒絕未列名 task、重複錯誤 task kind、第二 signer/control 入口及第二個 shared writer。只讀 capability task 不得宣告寫入 authority。
- **Reason**：F03 的 BridgeSignerCapabilityTask（實際簽署 exact digest）與 BridgeSubmitTask 重用抽象 WriteAuthority 後，main 既有 t30 邊界測試因字串唯一計數失敗；架構司裁決採 B，不新增 BridgeSignExactDigest／BridgeExternalTransactionBroadcast。
- **Affects**：R8, R9, R10, R12, R20；F03 契約宣告；crates/host/cli/tests/boundaries.rs 之 t30 allowlist 測試（小 fix PR）。
