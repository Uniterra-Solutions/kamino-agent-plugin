# Amendments — 20261228T1258Z-cross-chain-bridge

## 2026-12-28T13:40:43Z — 架構設計司司長（主任彙總）

- **Changed**：WriteAuthority 重用裁決與 boundary test 契約澄清（architecture.md 補充，不改原批准內容）：WriteAuthority 代表 Host 授予的效果能力，不按 plugin 或 task 名稱複製。橋接 task 可重用既有 `SignExactDigest` 與 `ExternalTransactionBroadcast`，前提是仍經同一 CLI Host、同一 signer-client、同一 Signer Host 入口及同一 frozen-bytes submit contract。boundary test 改為 authority 到合法 task 名稱的完整 allowlist 驗證，並拒絕未列名 task、重複錯誤 task kind、第二 signer/control 入口及第二個 shared writer。只讀 capability task 不得宣告寫入 authority。
- **Reason**：F03 的 BridgeSignerCapabilityTask（實際簽署 exact digest）與 BridgeSubmitTask 重用抽象 WriteAuthority 後，main 既有 t30 邊界測試因字串唯一計數失敗；架構司裁決採 B，不新增 BridgeSignExactDigest／BridgeExternalTransactionBroadcast。
- **Affects**：R8, R9, R10, R12, R20；F03 契約宣告；crates/host/cli/tests/boundaries.rs 之 t30 allowlist 測試（小 fix PR）。

## 2026-12-28T14:23:33Z — 架構設計司司長（主任彙總）

- **Changed**：新增 Solana event-account boundary 與 Bridge preview CAS boundary（架構補充，不改原批准需求）：
  「Solana event-account boundary：CCTP burn 所需 ephemeral event-account 由 Signer Host 以記憶體內一次性 capability 產生及簽名。它不是 Solana 主 slot，不能簽任意 digest、EVM request 或另一 transfer。Host 只接收 public key、signature 和 frozen signed bytes；private key 不進 Host、store、preview 或 audit。主 slot 與 event capability 的 identity、unlock state、audit 和權限完全分離。source unknown 只重送同一 frozen bytes，不能重建或重燒。reclaim 使用原始 rent payer，P0 不保留五天的 event private key。」
  「Bridge preview CAS boundary：preview 以 digest immutable 保存。重模擬永遠建立新 preview，舊 preview 只轉為 stale／superseded／claimed／signed 歷史。BridgeRecordTask 以 expected record_revision 原子更新每一步的 current_preview_digest，只有該步尚未 claim／sign／broadcast 才允許 pointer replacement。這不是覆蓋 preview。CAS conflict 不簽送、不重試、不改另一 session 的 pointer。執行時重模擬不相符即停止並要求新確認，新 preview 不代表使用者同意。」
- **Reason**：I09 完成後發現 (1) CCTP V2 Solana burn 的 messageTransmitter event account 需新帳戶簽章，現行 Signer Host 只有單一 Solana slot，Solana→EVM 真實 burn execute 安全 fail-closed，R1 雙向未達；(2) I08 record CAS 阻止在已持久化 simulated step 上覆蓋 digest，需以 current pointer + immutable preview 修語義以符合 R9/R15/R19。
- **Affects**：R1, R9, R10, R12, R15, R19；F02 signer protocol／signer-client／Signer Host／solana-cctp／Host CLI（Fix A，Solana ephemeral event-account capability）；I01/I08/store／bridge data／Host CLI（Fix B，preview current pointer 語義）。
