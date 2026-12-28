---
plan_id: 20261228T1258Z-cross-chain-bridge
title: uniclaviger 跨鏈橋操作能力（CCTP V2 + EVM 適配 + CLI + skills）
stage: approved
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-28T12:58:00Z
updated_at: 2026-12-28T17:10:00Z
supersedes: null
---

# uniclaviger 跨鏈橋操作能力

董事長要求為 uniclaviger 添加跨鏈橋操作能力：建立 CCTP 適配 plugin、EVM 適配 plugin（預設 public RPC，初步支援 Ethereum、Arbitrum One）、擴展 CLI、正交操作做成 skill；前提是只用 RPC + private key 完成交互。

- [需求與驗收 R1–R20](requirements.md)：原生 USDC、Ethereum／Arbitrum One ↔ Solana 雙向、預設 Standard 可選 Fast、逐筆確認、查詢與續辦入 P0、雙端自有帳戶、六項 skills；v0.2 按現行契約修訂 R2/R8–R10、新增 R18–R20；D4a 已定為共用 signer 入口、D4b 只禁明文（兩端允許受保護加密私鑰檔）；全部取捨已批准。
- [宏觀架構方案](architecture.md)：data／components（task-contract、bridge-transfer、terminal）／plugins（cctp、evm［ETH + Arbitrum immutable profiles］、solana-cctp、signer-client/openssl-signer、store、rpc/solana-tx/tx-submit）／host（CLI Host、Signer Host）＋六項 skills；董事長 2026-12-28 已定案。
- [任務切分（F01–F06 前置、I01–I12 實作）與 R1–R20 覆蓋表](tasks.md)：foundation 最大並行 4、implementation 最大並行 8；主任已核對 R# 覆蓋、依賴與檔案範圍不重疊；董事長 2026-12-28 已批准開始實作；I12 主任獨立驗收已完成，見 acceptance.md。

- [I12 主任獨立驗收紀錄](acceptance.md)：R1–R20 離線全部通過；main `1e500f4a35a015d881bb1c396d281691ee35fb73`，154 suites 967 passed / 0 failed / 4 ignored，doc 242 passed；主網真實簽送／到帳／公共 RPC 等列上線後觀察；知識庫 generated branch maps stale 列為文件 debt。
