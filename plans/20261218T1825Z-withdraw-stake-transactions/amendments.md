# 20261218T1825Z-withdraw-stake-transactions 修訂紀錄

本檔只追加，不覆寫既有條目。每條註明生效時間、來源、修訂對象及影響。任何範圍、安全邊界或確認政策的變更，先在此追加，再更新相應文件。

## 2026-12-18T18:27:00Z — 加入董事長 OpenSSL 加密私鑰與 CLI 不讀金鑰方向

來源：董事長透過董事長辦公廳主任轉達：

> 董事長對 withdraw/stake 交易的架構新增方向：1) 可以寫一個 OpenSSL 插件，讓私鑰通過 OpenSSL 加密儲存；2) 讓 CLI 可以不讀取金鑰就送交易。請把這兩點納入正做的 plan 架構設計，評估並在 plan 中寫清楚：金鑰庫格式與 OpenSSL 用法；簽名邊界（in-process crate、獨立本地 process/Unix socket、openssl CLI 子程序）各自威脅模型、權限與可驗收方式，令「CLI 不讀金鑰」可測試、可證明；列出 passphrase 每次輸入 vs 本地 agent 快取、硬體錢包等由董事長決定的選項，不要自行定調；不得把私鑰或 passphrase 放入 version control、local binding store、CLI args/env log 或測試 fixture。

影響（本計劃初始草案即納入，尚無先前批准版本）：

- `requirements.md`：新增 R2（簽名者分離與秘密保護）、R3（preview／確認綁定）、R7（signer 只簽精確訊息）、R10（預設離線、測試金鑰執行時產生、主網只 opt-in 模擬）、R12（報告不洩漏）；新增待董事長決定的 signer 部署、passphrase 政策、硬體錢包選項。
- `architecture.md`：新增 §5 簽名與金鑰安全邊界（PKCS#8 加密 PEM、OpenSSL 實測、passphrase／權限／零化／failure handling、四種 signer 邊界威脅模型與可驗收方式、Unix socket 協議與 CLI 不讀金鑰的證明）；§4 五層改為 CLI Host 與獨立 Signer Host 兩個 actor、新增 `signer-client`／`openssl-signer`／`host/signer`；§6 交易流程加入 `GetIdentity`／`SignMessage`；§8 測試加入 signer 邊界與秘密衛生；§10 加入待決問題。
- `tasks.md`：T3／T4 拆為 signer protocol client 與 OpenSSL signer + Signer Host；PR1–PR11 更新依賴與驗收；所有測試金鑰與 passphrase 只可在測試執行時於暫存目錄動態產生，不進版本庫或 fixture。

## 2026-12-18T18:30:00Z — 草案建立（尚無先前修訂）

本計劃由 `draft` 開始，承接 `20261217T1514Z-wallet-positions` 的唯讀設計與 `20261218T1359Z-live-rpc-portfolio` 的真實來源設計；尚未經董事長批准，未開始任何寫入交易實作，不改 main、不改版本號。

## 2026-12-18T18:45:00Z — 董事長澄清：範圍收窄為 KLend obligation 抵押品注入與提取

來源：董事長透過董事長辦公廳主任澄清：

> 支援「我們這個錢包的抵押品 withdraw 和抵押品注入功能」——即 Kamino Lending（KLend）obligation 的 collateral deposit 與 collateral withdraw，不是 Earn vault withdraw、Farms stake 或 Liquidity。「stake」按董事長澄清理解為抵押品注入，不是 Farms staking。

修訂（取代本計劃先前草案的產品範圍）：

- P0 只保留兩個 KLend lending obligation 操作：`deposit-collateral`（`depositReserveLiquidityAndObligationCollateralV2` 及 `refreshReserve`／`refreshObligation`／`ComputeBudget`／可選 ATA）與 `withdraw-collateral`（`withdrawObligationCollateralAndRedeemReserveCollateralV2` 及同類前置）；支援任何已綁定錢包及既有 wallet-owned obligation（範例：錢包 `Cv4Yf4…9zo9r` 的兩個 obligation／market）。
- P0 只接受既有 obligation，**不支援 `initObligation`**（列待董事長決定／P1）；不處理 KLend 提款佇列入隊、borrow／repay、leverage、farm collateral；`deposit` 輸入 SPL liquidity base units（requested → protocol minted collateral floor → actual deposited liquidity ceil ≤ requested）；`withdraw` 預設輸入 collateral cToken base units（或 `--all` 取 deposited amount），preview 同時顯示 expected liquidity floor 與 bounds；是否支援以 liquidity token base units 指定提款列待董事長決定。
- 由 P0 移出：Earn Vault withdraw、Farms stake／unstake／withdraw-unstaked、Liquidity withdraw-all、KLend reserve 單純 cToken redemption。KTX klend deposit／withdraw 因缺少 obligation 參數，P0 不用於建構交易，也不簽 opaque base64；只保留解碼驗證 adapter 評估。
- 保留董事長 OpenSSL 方向與全部安全邊界：PKCS#8 v1 加密 PEM Ed25519、OpenSSL 解密／`pkeyutl -sign -rawin`、passphrase 只由 Signer Host 取得、獨立本地 Signer Host + Unix socket（建議基線；待董事長選 signer 形態／passphrase 政策／硬體錢包預留）、CLI／Host 不連結 OpenSSL、不讀金鑰、可證明邊界、preview＋不可變意圖＋二次確認（無 `--yes`）、必先 simulate、簽名後只重送同一 bytes／不自動重簽、金鑰與 passphrase 不入 args／env／log／磁碟／版本庫／fixture。
- `requirements.md`、`architecture.md`、`tasks.md` 已按新範圍重寫；PR 拆分縮減為 PR1（contract／狀態機／骨架）、PR2（solana-tx＋tx-submit）、PR3（signer-client＋openssl-signer＋Signer Host）、PR4（KLend collateral 插件）、PR5（CLI／terminal 整合）、PR6（邊界審計／文件／opt-in 主網模擬）。stage 維持 `draft`；未開始實作、不改 main、不改版本號。


## 2026-12-18T18:58:00Z — 董事長定案全部選項（plan 定稿）

來源：董事長透過董事長辦公廳主任轉達六項決定：

1. Signer 形態：獨立本地 Signer Host＋Unix socket（A）。
2. Passphrase 政策：Signer Host 記憶體快取解鎖（B）：idle timeout／lock、zeroize；TTY／fd 解鎖入口。
3. `initObligation`：P0 支援——`deposit-collateral` 在目標 market 沒有 wallet-owned obligation 時自動建立 obligation；preview 必須明示建立與 rent 並經二次確認，不得默默建立。示例錢包兩個既有 obligation 情況仍走不建立新 obligation 路徑，另加無 obligation 錢包自動建立案例。
4. Withdraw 金額輸入語義：collateral cToken base units＋`--all`（A）。
5. 主網真實寫入門檻：只允許手動 opt-in 主網模擬，不允許 P0 真主網寫入（A）。
6. 硬體錢包：P0 起預留同一 signer protocol 的 provider 欄位與錯誤碼（只設計不實作）。

影響：

- `requirements.md`／`architecture.md`／`tasks.md`／`README.md` 同步更新定稿：新增 §2.7 obligation 目標選擇與自動建立（完整 account scan 0／1／多／失敗、Vanilla tag=0/id=0/seeds default、`initUserMetadata` 如需＋`initObligation`＋refresh＋`deposit V2` 同一交易原子次序、PDA／UserMetadata、rent 1032／3344 bytes、preview／digest／報告、失敗與競態）；新增 Signer Host 記憶體快取解鎖生命週期（`Locked`／`Unlocked`、`kamino-signer serve/unlock/lock/status`、TTY／fd、idle timeout 預設 300 秒、explicit lock、SIGTERM、key 檔變更、失敗計數、EVP_PKEY 快取與 zeroize、control socket 與 sign socket 分離、provider 欄位預留）；更新 R1–R12、fail-closed 表、狀態機、報告欄位／錯誤碼、測試與 6 個 PR 內容。
- 說明：董事長原第 3 項提到「是否允許指定 id」由架構明確設計：P0 不允許指定 tag／id／seed，自動建立只支援 Vanilla tag=0、id=0、seed1=seed2=default；同一 market 多個 obligation 以 `--obligation` 選既有，不自動建立第二個；指定 id 或其他 tag 列未來 P1／另案。若董事長要 P0 支援指定 id 需另行裁決。
- stage 仍 `draft`（待董事長批准 plan）；不開始實作、不改 main、不改版本號。

## 2026-12-18T19:10:00Z — T1 實作澄清：control protocol 純資料置於 `plugins/openssl-signer`（不進 CLI-facing data）

來源：PR1（T1）實作時發現 T1 內容同時要求 `data/shared` 含 signer protocol／control protocol 純資料，以及 Done when「control protocol 型別不能從 CLI crate 匯入」。若把 control protocol 放在所有 CLI crate 都依賴的 `kamino-agent-data`，CLI crate 即可直接匯入含 passphrase 的 control 型別，與安全邊界衝突。

修訂（只影響 T1 宣告位置，不變更任何產品範圍／行為）：

- `kamino-agent-data::signer` 保留 CLI-facing signer protocol 純資料（`SignerProvider`、`SignerIdentity`、`SignMessageRequest`、`SignedMessage`、`SignerRequest`／`SignerResponse` 等），不含 control 型別或 passphrase。
- control protocol 純資料（`ControlRequest`／`ControlResponse`／zeroizing `PassphraseBytes`）改置於 `kamino-agent-plugin-openssl-signer::control`；只有 `kamino-agent-host-signer` 依賴該 crate，`host/cli`、`signer-client`、`components/write-transaction` 與其他 CLI-facing crate 不依賴它，並以 `compile_fail` doctest 證明無法從 CLI-facing data 或 signer-client 匯入。
- 其餘 T1 contract outputs、狀態機、依賴限制與驗收維持不變。

## 2026-12-18T19:20:00Z — T1 鎖定新增相依版本

來源：PR1（T1）實作。

- 根 `Cargo.toml` 新增並由 `Cargo.lock` 鎖定：`base64 0.22`（lock 0.22.1）、`ed25519-dalek 2`（lock 2.2.0）、`openssl 0.10`（lock 0.10.82，只出現在 `plugins/openssl-signer` 與 Signer Host 相依樹）、`sha2 0.10`（lock 0.10.9）、`zeroize 1.8`（lock 1.9.2）、`solana-pubkey 2.2`＋`curve25519`（lock 2.4.0）、`solana-message 2.2`（lock 2.4.0）。
- 既有 crate 只加 manifest 相依：`plugins/klend`（`base64`、`sha2`、`solana-pubkey`）、`plugins/terminal`（`serde_json`）、`host/cli`（`component-write-transaction`、`plugin-signer-client`、`plugin-solana-tx`、`plugin-tx-submit`）；不改唯讀原始碼或行為。`host/signer` 不在 `workspace.dependencies`（與既有 `kamino-agent-host` 一樣為 binary package，由 workspace member glob 納入）。
- 所有 crate 沿用 workspace version `0.1.0`；不改版本號。

## 2026-12-18T19:28:42Z — T2（PR2）實作澄清：交易編譯輸入封套與 RPC 型別

來源：PR2（T2，`plugins/solana-tx`＋`plugins/tx-submit`）實作。

修訂（不改 T1 已定案 contract 型別、不改產品範圍、不改版本號）：

- `solana-tx`：T1 `TransactionPlan` 只含可驗證 plan 資料，沒有 fresh recent blockhash、fee payer 或已解析 ALT 帳戶內容；T2 以插件本地 `CompileRequest`（`plan`＋`fee_payer`＋`recent_blockhash`＋已解析 `LookupTable` 陣列）作為編譯任務輸入封套，輸出 `CompileOutcome` 同時提供 `UnsignedMessage` 與 `MessageDigest`（SHA-256 of unsigned message bytes），不修改 `kamino-agent-data` 或 T1 task-contract 契約。`TransactionPlan` 不變。
- `solana-tx`：簽名為 Ed25519 對完整未簽 message bytes 簽名（Solana 慣例）；`MessageDigest` 為該 message bytes 的 SHA-256 供 signer protocol／報告使用；簽名組裝以確認錢包（fee payer 公鑰）本地驗簽並拒絕多重 signer、公鑰不符、fee payer 不符、無效簽名及非 1,232-byte 交易。
- `solana-tx`：1,232-byte 上限以完整序列化 signed transaction（compact-u16 簽名數＋64-byte 簽名＋message bytes）計算並在編譯與簽名組裝時 fail closed `TransactionTooLarge`；未簽 message 仍受 T1 `MAX_UNSIGNED_MESSAGE_BYTES = 1,232` 限制。
- `solana-tx`：編譯依 `InstructionKind` 驗證固定 P0 頂層程式 allowlist（`ComputeBudget`、KLend program、Associated Token program）；解碼同樣拒絕 allowlist 以外頂層程式（`UnknownProgram`），以供 KTX adapter／debug 對照前拒絕未知程式。解碼不驗簽，只解析與解壓縮 ALT；簽名驗證由組裝任務在確認 fee payer 後執行。
- `tx-submit`：T1 data 無 RPC 請求／回應型別，T2 以插件本地公開型別（`SolanaRpcTransport`、`TxSubmitConfig`、`Commitment`、per-call outcome 型別、`TxSubmitError`、`TxSubmitTask`）封裝 RPC，重用 T1 `SignedTransaction`、`UnsignedMessage`、`SimulationOutcome`、`SignatureBytes`；非 mainnet 全部方法零請求回 `UnsupportedNetwork`；送交易 session 凍結首次 `SignedTransaction` bytes，後續只接受同一 bytes 重送，不同 bytes 本地拒絕零請求。
- `tx-submit`：`simulateTransaction` 結果以 `err != null`／log 錯誤行判定失敗，並將已知 KLend／Solana 錯誤名稱（R7 所列與固定錯誤碼）映射為 `SimulationOutcome::Failed { error: WriteErrorCode }`，無法辨識者回 `SimulationFailed`；`sendTransaction` 的 duplicate／already processed、blockhash expired、preflight simulation error 與未知 JSON-RPC error 分類為 `SendOutcome` 或固定 `TxSubmitError`，不重試、不 sleep、不輪詢。
- 相依：`tx-submit` 新增 `serde_json.workspace = true`（T1 已鎖定 `serde_json 1.0`，非新 crate）；`solana-tx` 新增 dev-dependency `serde_json.workspace = true`；`Cargo.lock` 僅更新此二 package 的依賴清單，未改任何 crate 版本。fixtures 新增 `fixtures/transactions/**` 與 `fixtures/rpc/**`，全為公開金鑰／合成交易向量與 scripted RPC 回應，無私鑰或 passphrase；簽名測試金鑰於測試執行時由 `/dev/urandom` 動態產生、僅存在記憶體。

## 2026-12-18T19:52:00Z — T5（PR5）實作澄清：Host／CLI 寫入流程、reserve 讀取與離線驗收

來源：PR5（T5，`plugins/terminal`＋`host/cli`）實作。

修訂（不改產品範圍、不改 T1–T4 已定案契約型別、不改版本號）：

- T4 插件新增一個 additive 讀取任務宣告：`ReserveTargetRequest` 與 `KlendCollateralTask::read_reserve_target`，回傳 `ReserveSnapshot`（含 liquidity mint／decimals／version／status）。原因是 Host 在建立 `WriteIntent` 前需要 `liquidity_mint`，而 T4 既有 `discover_obligations`／`read_obligation_target`／`read_reserve_target` 沒有提供單一 reserve 的唯讀快照；此方法只重用既有 decode/validate，不改既有 T4 任務行為或預設測試。`plugins/klend/tests/public_surface.rs` 的 allowlist 相應新增此公開宣告。
- `host/cli` Host 寫入流程以 T1 `ConfirmationTask`／`ExecutionTask` 表驅動狀態機推進，並新增 HostTasks 寫入任務埠（signer identity／discover／read reserve／read obligation／rent／balance／deposit／withdraw plan／blockhash／compile／simulate／fee／sign／assemble／submit／resend／status／block height／preview & report projection）；T2／T3／T4 插件實作留在 `RealTaskRunner` 的 wiring adapter。Host 表外以注入的 `HostSleeper` 與 `HostClock` 管理 status 輪詢、同 bytes 重送退避、嘗試上限與確認 TTL 過期；無睡眠的讀寫狀態表。
- `HostConfig` 新增 additive 設定：`with_signer_socket`（只收 sign socket 路徑，不收金鑰路徑／passphrase）、`with_write_confirmation_ttl`、`with_write_attempts`；`RealTaskRunner` 新增 `with_write_transport`／`with_write_rpc_url`／`with_signer_socket` 供離線驗收注入 scripted RPC 與 fake signer。`WriteHostRequest`／`WriteHostOutcome`／`Host::run_write`／`Host::new_with_sleeper`／`HostIo::confirm_write` 為 additive 公開介面；唯讀 `Host::run`、`HostCommand`、設定與輸出完全不變。
- 確認 digest 綁定 exact snapshot quote bounds（由 T4 plan 的 quote 值換算 min=max）與 signer public key；CLI confirmation nonce 固定為 `kamino-cli-write-v1` 以便兩階段（preview／`--confirm-digest`）在相同意圖與鏈上快照下重建相同 digest；任何 existing↔create、金額、quote、rent 或 signer 變動都會使舊 digest 不匹配。TTY 文字模式要求輸入完整 confirmation digest；非 TTY／`--json` 只輸出 preview 並要求第二階段 `--confirm-digest`；無 `--yes`。
- `host/cli/Cargo.toml` additive 相依：正常相依新增 `serde_json.workspace = true`（讀取 `getBalance` 回應與 scripted RPC 測試；已由 T1 鎖定版本）；dev-dependencies 新增 `base64`／`bs58`／`ed25519-dalek`／`solana-pubkey`（皆為 T1/T2 已鎖定版本），僅用於離線 fake signer server／scripted RPC 測試在執行時動態產生測試金鑰與簽名，不提交任何密鑰或 passphrase。`Cargo.lock` 僅更新 `kamino-agent-host` package 依存清單，不改任何 crate 版本。
- P0 主網真寫入界線：不新增任何真主網送出測試、`#[ignore]` 主網寫入流程、`--yes` 或真金鑰路徑；T5 全流程僅以 fake signer server＋scripted RPC／時間／config 離線驗收，mainnet opt-in smoke 仍屬 T6 且只做未簽模擬。CLI 不提供 `--obligation-id`／`--obligation-tag`（未知選項以固定錯誤拒絕），`deposit-collateral` 只接受 `--liquidity-base-units`、`withdraw-collateral` 只接受 `--collateral-base-units` 或 `--all`。
- 測試：terminal 新增 preview／report 文字與 JSON 投影、TTY／非 TTY 確認任務；host 新增 scripted HostTasks wiring（順序／傳值／單次簽名／不重簽／唯讀不初始化寫入任務）、fake signer server＋scripted RPC／clock／sleeper 的 existing（兩個示例市場資料）與 create deposit／withdraw／obligation close／fail-closed 矩陣／simulation 分類／submit 終態 acceptance、CLI 不讀金鑰掃描（cargo tree、binary symbol、source scan、fake request、control socket 不在 CLI）；fixtures 仍為合成的公開帳戶資料，測試時將 owner 改寫為執行時產生的公開測試錢包以取得可驗簽的 fake signer 簽名，不存任何私鑰。

## 2026-12-18T20:20:00Z — T6（PR6）實作澄清：文件、邊界審計與 opt-in 主網模擬 smoke

來源：PR6（T6，文件／邊界審計／opt-in 主網模擬 smoke）實作。

修訂（不改產品範圍、不改 T1–T5 定型契約、不改版本號）：

- 主網模擬 smoke 與既有唯讀查詢 smoke 並存於 `crates/host/cli/tests/mainnet_smoke.rs`，兩者皆為 `#[ignore]`，需 `KAMINO_RUN_MAINNET_SMOKE=1` 且僅手動執行；模擬 smoke 只透過公開 `RealTaskRunner`／`HostTasks` 讀取公開主網帳戶、編譯 canonical 未簽 message 並呼叫 `simulateTransaction`，以 recording transport 斷言只出現讀取／模擬方法、沒有 `sendTransaction`／`getSignatureStatuses`，不讀金鑰、不連 signer、不簽名、不送出。公開錢包／market／obligation／reserve、operation 與金額皆可用環境變數覆寫，預設用公開 fixture 範例。
- 因主網真實鏈上狀態可能觸發 fail-closed 前置條件（例如 reserve stale／farm collateral／帳戶 layout 驗證）或 RPC 失敗，模擬 smoke 在 discovery／read／plan／compile／simulate 被拒時印出固定錯誤碼 observation 後正常結束，不視為發布門檻失敗；成功到達模擬則印出 message／digest／指令摘要／`SimulationOutcome`／RPC 方法清單。此與「只作觀察、不設價格／延遲 parity 門檻」一致。
- 新增 `crates/host/cli/tests/signer_boundary_audit.rs` 補強 T6 邊界審計：CLI／signer-client 相依樹與 binary 符號不含 OpenSSL／金鑰解析器／control protocol／Signer Host；CLI-facing crates 原始碼無秘密欄位或 control 型別；repo 追蹤檔無私鑰／passphrase／keypair 檔名、完整 PEM 私鑰 block 或 Solana keypair JSON 形狀。既有 `write_boundaries.rs` 保留。預設 `cargo test` 不執行任何網路測試；repo 目前沒有根 CI workflow，日後 CI 只跑預設離線測試，不跑 `#[ignore]` smoke。
- `docs/signing/**` 記錄 OpenSSL 生成加密 PKCS#8 Ed25519 金鑰、格式與權限、`kamino-signer serve`／`unlock`／`lock`／`status`、control socket 權限／peer UID、passphrase TTY／fd 入口與失敗冷卻、idle timeout／lock 原因／zeroize／`RLIMIT_CORE=0`、provider `hardware` 預留與限制；P0 不新增 `kamino-signer init` 子命令，金鑰生成文件以 OpenSSL CLI 為準；`--openssl-path` 只作設定記錄，不執行 OpenSSL 子程序。
- 手動 opt-in 觀察（網絡可用）：既有唯讀查詢 smoke 成功（wallet `Cv4Yf…9zo9r`，2 positions／8 sections）；主網模擬 smoke 以預設公開範例執行時在 `read_reserve_target` 被 fail-closed 拒絕（`CollateralStakedInFarm`／先前觀察到 `ReserveStale`），故只記錄 observation、未到達 simulate。另以主網其他公開 fresh obligation／reserve 參數嘗試時，read_reserve_target 因真實主網 reserve vault 位址與 T4 fixture／vendor PDA 推導不符而回 `ContractViolation`；此為已合併 T4 的鏈上相容性殘留問題，不在 PR6 範圍內修改 T4，留待另行處理。

## 2026-12-18T20:17:00Z — T4（PR7）KLend 主網 reserve PDA 相容性修正與離線向量

來源：PR7 worker 依 PR6 手動 opt-in 主網唯讀觀察，核對 `vendor/klend`（`release/v1.28.1`，含 `libs/klend-interface`）與公開主網帳戶後修正 T4／PR4 相容性缺陷。

核對結果：

- `vendor/klend/libs/klend-interface/src/pda.rs` 與 `programs/klend/src/utils/seeds.rs`：obligation `[tag, id, owner, market, seed1, seed2]`、user metadata `[b"user_meta", owner]`、market authority `[b"lma", market]`、referrer token state `[b"referrer_acc", referrer, reserve]` 的 seeds 與次序均與 T4 相符；帳戶 layout offset／大小（Obligation 3344、Reserve 8624、UserMetadata 1032；discriminator、deposit/borrow stride、ReserveConfig、oracle、withdrawal cap、elevation groups、withdraw queue）亦與 `vendor/klend/libs/klend-interface/src/state/**` 相符。新增解碼 Reserve `fee_vault`（offset 192）。
- 唯一主網相容性缺陷在 reserve 衍生帳戶：vendor `release/v1.28.1` 的 `init_reserve_pdas` 使用 `[seed, reserve]`（current），但公開主網較早建立的 Reserve 帳戶所儲存欄位符合 legacy `[seed, market, mint]`，兩種 scheme 目前同時存在（例如公開主網 `D6q6…`、`37Jk…` 四個欄位符合 legacy；`5rvX…` 四個欄位符合 current）。原 T4 只接受 current 並要求 stored 欄位等於它，因此 fresh 主網 reserve 的 `read_reserve_target` 回 `ContractViolation`。
- V2 指令 discriminators（`depositReserveLiquidityAndObligationCollateralV2`、`withdrawObligationCollateralAndRedeemReserveCollateralV2`）、`initUserMetadata`／`initObligation`／`refreshReserve`／`refreshObligation` 的 Anchor discriminator、args 與帳戶次序，以及 refresh_reserve／refresh_obligation remaining accounts（含 referrer token state fee taker/padding 次序與 optional farm placeholder）均與 vendor 原始碼及 `klend-interface` 相符。

修訂（不改產品範圍、不改 T1–T3／T5 對外契約、不改版本號、不新增依賴）：

- `plugins/klend`：reserve PDA 驗證改為接受且要求同一個完整 scheme 的 `liquidity_supply`／`fee_receiver`／`collateral_mint`／`collateral_supply` 全數符合 current `[seed, reserve]` 或 legacy `[seed, market, mint]`；混用 scheme、任一欄位錯誤或 fee receiver 錯誤一律 fail closed `ContractViolation`。交易計劃仍使用已驗證 Reserve 帳戶內儲存的位址（與 V2 handler 的 `address = reserve.load()?.liquidity...`／`collateral...` 約束一致），不自行以 PDA 取代 stored 位址。公開 surface 未新增公開宣告。
- `fixtures/klend/collateral/**`：合成／離線 fixture 更新；`existing-7u3.json` 與 `no-obligation-7u3.json` 的 7u3 reserves 使用 legacy scheme 位址（含 fee），`existing-btu.json` 使用 current scheme 位址（含 fee）；manifest 註明 synthetic/offline 與兩 scheme；新增 `pda-vectors.json` 固定向量（reserve current/legacy 四欄位、obligation、user metadata、market authority、referrer token state）。
- 測試：`src/tests/vendor_vectors.rs` 新增 vendor seed 邏輯固定向量與 deterministic property/roundtrip（PDA 推導、discriminator SHA-256、Reserve/Obligation/UserMetadata 編碼後解碼往返、截斷／壞 discriminator／壞版本／零 owner 拒絕）；integration 測試新增 current／legacy fixture 驗證、混用 scheme 與錯誤 fee 拒絕、fixture 固定向量對照。所有預設測試離線，不需網路或真實金鑰。
- 手動 opt-in 主網唯讀觀察（`KAMINO_RUN_MAINNET_SMOKE=1`，只建立未簽交易／simulate，不簽名、不送出、不讀金鑰；不作 CI／發布門檻）：
  - 預設公開範例（wallet `Cv4Yf…`、market `7u3He…`、obligation `FWNc…`、reserve `D6q6…`）：`stage=read_reserve_target refused=CollateralStakedInFarm`（主網該 reserve 現在 `farm_collateral` 非 default，屬預定 fail-closed）。
  - Btu 範例（wallet `Cv4Yf…`、market `Btu…`、obligation `2Cep…`、reserve `5rvX…`、deposit `1000000`）：current scheme reserve 驗證通過（`read_reserve_target` 成功），`stage=plan refused=ObligationStale`。
  - legacy scheme 觀察（wallet `J5M4…`、market `7u3He…`、obligation `Ppjgr…`、reserve `febG…`、withdraw `1000000`）：legacy reserve 驗證通過（通過 `read_reserve_target`），`stage=plan refused=CollateralStakedInFarm`，因該 obligation 另有 `D6q6…` borrow reserve 目前帶 farm collateral；未簽名未送出。
