# Kamino Agent Plugin｜KLend Obligation 抵押品交易工程任務（草案）

配合 `20261218T1825Z-withdraw-stake-transactions` 架構草案。此為設計估算，未派工、未實作；所有 T／PR 編號只在本計劃內使用。P0 首版只做 KLend obligation 的 collateral deposit（抵押品注入）與 collateral withdraw（抵押品提取），支援任何已綁定錢包與既有 wallet-owned obligation；不做 Earn Vault withdraw、Farms staking、Liquidity withdraw、`initObligation`、borrow／repay、queue 入隊。

範圍、signer 部署、passphrase 政策、硬體錢包預留、是否支援 `initObligation` 與提款輸入語義待董事長裁決；下表先以建議基線（獨立本地 Signer Host + Unix socket；passphrase 每次由 Signer Host 輸入；V2 canonical；withdraw 以 collateral cToken base units 為預設）估算。裁決不同時先 append-only 修訂 `amendments.md` 再派工。

## 工程次序與依賴

T1 集中定義共用資料、契約、狀態機與所有新 crate 骨架並鎖定依賴（只 T1 改根 `Cargo.toml`／`Cargo.lock`），之後 T2（solana-tx＋tx-submit）、T3（signer 三件組）、T4（KLend collateral 插件）可並行。T5 組裝完整 CLI／terminal 寫入流程（依賴 T1–T4）。T6 做邊界審計、文件與 opt-in 主網模擬 smoke（依賴 T5）。所有預設測試離線、不連網、不用真金鑰；公開介面以 compile_fail 與 allowlist 測試守住。

| 需求 | 實作與驗證任務 | 獨立判定依據 |
|---|---|---|
| R1 | T1、T5、T6 | 唯讀命令零回歸；範圍外操作與非 mainnet 在讀取 signer 前拒絕 |
| R2 | T1、T3、T5、T6 | CLI 相依樹／符號／原始碼無 OpenSSL／金鑰解析；秘密不入設定、日誌、輸出、args、env、fixture |
| R3 | T1、T4、T5 | preview 欄位、確認 digest、改目標／金額／過期／取消拒簽；文字與 JSON 同義 |
| R4 | T1、T4、T5 | deposit requested → minted collateral floor → actual liquidity ceil ≤ requested；withdraw collateral → liquidity floor；零／溢位／u64 邊界；無 f64 |
| R5 | T1、T4、T5 | 兩個範例 obligation 與任意錢包：不存在／owner／market／reserve 不符全部拒絕；無自動 initObligation |
| R6 | T1、T2、T4、T5 | V2 指令、refresh 次序、帳戶順序、PDA、args、compute budget、ATA、1,232-byte 限制；未知程式／額外指令／KTX opaque 拒絕 |
| R7 | T1、T2、T5 | 簽名前模擬；health／LTV、liquidity、queue／cap、farm stake、stale／emergency、bounds 全部 fail closed 不簽名 |
| R8 | T1、T3、T5 | signer 只收 message bytes、回簽名＋公鑰；本地驗簽；公鑰等於確認錢包；單次簽名 |
| R9 | T1、T2、T5 | 凍結 signed bytes；只重送同 bytes；先查 status；不重簽；unknown／expired 終態；obligation close 報告 |
| R10 | T1–T6 | 預設全離線、scripted double、執行時生成測試金鑰；opt-in 僅主網模擬 |
| R11 | T1、T5、T6 | 五層依賴／public surface／表驅動；binding store 與既有唯讀路徑不變 |
| R12 | T1、T5、T6 | WriteReport 文字／JSON 同義、固定錯誤碼、不洩漏、不 panic |

## T1　共用交易資料、任務宣告、組件狀態機與 crate 骨架

- Requirements: R1–R12
- Contract: yes
- Contract outputs: 本節列出的 data／task-contract 型別與 TaskKind／WriteAuthority；新 crate 可編譯骨架；根 manifest 依賴與 lockfile；公開面 allowlist／compile_fail
- Depends on: none
- Files:
  - 根 `Cargo.toml`、`Cargo.lock`
  - `crates/data/shared/src/**`、`crates/data/shared/tests/**`
  - `crates/components/task-contract/src/**`、`crates/components/task-contract/tests/**`
  - 新 `crates/components/write-transaction/{Cargo.toml,src/**,tests/**}`（`machine!` 狀態機、純操作、public surface）
  - 新 crate 骨架（Cargo.toml、最小 `lib.rs`／mod 宣告與 compile_fail doctest；實作留待 T2–T4）：`crates/plugins/{solana-tx,tx-submit,signer-client,openssl-signer}/**`、`crates/host/signer/**`（套件 `kamino-agent-host-signer`、binary `kamino-signer`；不得被 `host/cli` 依賴）
  - 既有 crate 只加 manifest 依賴（`plugins/klend`、`plugins/terminal`、`host/cli`）；不改唯讀行為
- 內容:
  - `data/shared`：`WriteOperation::{DepositCollateral, WithdrawCollateral}`、`WriteIntent`、`AmountSpec::{LiquidityBaseUnits(u64), CollateralBaseUnits(u64), AllCollateral}`、`WriteTarget::{KlendObligation { market, obligation }, KlendReserve { reserve, liquidity_mint }}`、`ObligationSnapshot`、`ReserveSnapshot`、`CollateralQuote`（deposit requested／actual／minted；withdraw collateral／expected liquidity／bounds；projected LTV 若可算）、`FeeBound`、`SignerPublicKey`、`SignerSocketPath`、`SignerIdentity`、`TransactionPlan`、`InstructionPlan`、`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignedTransaction`、`SimulationOutcome`、`WriteReport`、`WriteStatus`、`WriteErrorCode`、`ConfirmationDigest`、`Preview`、signer protocol 純資料。欄位私有、具名建構子、拒絕不洩漏原文。
  - `task-contract`：新增 `TaskKind::{ValidateWriteIntent, ConfirmWriteIntent, ReadObligationTarget, PlanKlendDepositCollateral, PlanKlendWithdrawCollateral, CompileTransaction, SimulateTransaction, SignMessage, SubmitTransaction, CheckSignatureStatus, ProjectWriteOutput}`（或 T1 等價命名）與 `WriteAuthority::{SignExactDigest, ExternalTransactionBroadcast}`；`HostExclusiveSharedWrite` 仍只給 binding store。
  - `components/write-transaction`：以 `machine!` 宣告並實作意圖驗證／確認任務與執行任務（`architecture.md` §6.4）；純函數只讀 data；不得命名插件或 host；bounded-exhaustive、digest 變異、single-sign、不重簽、obligation close 警告測試；`public_surface.rs`＋compile_fail doctest。
  - 根 manifest：新增上述 workspace members 與依賴；新增依賴限於簽名驗簽／橢圓曲線（必要時）、SHA-256、Base64、必要之 Solana 公鑰／PDA／訊息基本型別；**openssl 只可被 `plugins/openssl-signer` 使用，不得加入 `host/cli`、`plugins/signer-client` 或 component**；版本由 T1 鎖定並記錄。所有 crate 沿用 workspace version（不改版本號）。
  - `host/signer` 只宣告 `kamino-signer` binary 與 Signer Host 任務表骨架，依賴 data、task-contract、kernel、`plugins/openssl-signer`，不依賴 `host/cli`。
- Done when: 所有新宣告可從 crate 外匯入；既有 crate 編譯與測試全過；`cargo tree -p kamino-agent-host` 不含 `openssl-signer`／`openssl`；狀態機窮舉與 public surface 測試通過；無秘密欄位型別進入 CLI-facing data。
- Verify: `cargo fmt --all -- --check && cargo check --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## T2　Solana 交易編譯與 RPC／送出共用插件（`plugins/solana-tx` + `plugins/tx-submit`）

- Requirements: R5、R6、R7、R8、R9、R10
- Contract: no
- Contract inputs: T1 的 `TransactionPlan`／`InstructionPlan`／`UnsignedMessage`／`SignedTransaction`／`SimulationOutcome` 與 RPC 回答分類
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/solana-tx/**`、`crates/plugins/solana-tx/tests/**`、`fixtures/transactions/**`（只公開交易／公開金鑰向量，絕不含私鑰或 passphrase）；`crates/plugins/tx-submit/**`、`crates/plugins/tx-submit/tests/**`、`fixtures/rpc/**`（公開錄製／合成，不含秘密）
- 內容:
  - `solana-tx`：canonical instruction／account meta 序列化、legacy／v0 message 編譯（含 ComputeBudget 與 ATA create 指令承載）、ALT 解析與解壓縮、1,232-byte 大小檢查、signer 排序與 fee payer 驗證、signature digest、message 反序列化（供 KTX adapter 或 debug 對照）、簽名組裝與驗簽；拒絕未知版本、重複帳戶衝突、超長 data、超限帳戶、缺 signer、未知程式。純函數在插件內部，對外只透過任務狀態機。
  - `tx-submit`：注入式 `SolanaRpcTransport`，封裝 `getLatestBlockhash`（明確 commitment）、`simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`）、`sendTransaction`（只收凍結 signed bytes）、`getSignatureStatuses`、`getBlockHeight`／`getFeeForMessage`（如需）；mainnet-only、非 mainnet 零請求；429／5xx／timeout／connection error／JSON-RPC error／duplicate-already processed／未知 status 分類；不在插件內 sleep、重試、輪詢或退避（Host 排程在表外）。
- Done when: 固定向量 legacy/v0/ALT 往返一致；1,232 邊界、超限、壞 base64、未知程式、額外 instruction、錯誤 signer 拒絕；scripted 傳輸覆蓋全部 R7／R9 回應分類、零請求非 mainnet、錯誤不變空成功、重送僅接受同一 signed bytes；無真網路。
- Verify: `cargo test --locked -p kamino-agent-plugin-solana-tx -p kamino-agent-plugin-tx-submit`

## T3　Signer 協議、OpenSSL 插件與獨立 Signer Host（`plugins/signer-client` + `plugins/openssl-signer` + `host/signer`）

- Requirements: R2、R3、R7、R10
- Contract: no
- Contract inputs: T1 的 signer protocol 純資料、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignerIdentity`；`plugins/openssl-signer` 的任務宣告
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/signer-client/**`、`crates/plugins/signer-client/tests/**`；`crates/plugins/openssl-signer/**`、`crates/plugins/openssl-signer/tests/**`；`crates/host/signer/**`、`crates/host/signer/tests/**`
- 內容:
  - `signer-client`：Unix domain socket 協議 client（長度前綴／版本協商、frame 上限、逾時、`GetIdentity`、`SignMessage` 只送完整未簽 message bytes、digest、network=mainnet-beta、request id、回應解析、固定錯誤碼）；**不得依賴 openssl、openssl-signer、任何 PEM／金鑰解析、金鑰路徑欄位或 passphrase 型別**；fake signer server 測試正常、未知版本、惡意 frame、逾時、斷線、拒絕、公鑰不符、錯誤簽名長度，斷言請求不含檔案路徑、私鑰、passphrase 或環境值。
  - `openssl-signer`：只支援 Ed25519 PKCS#8 v1 加密 PEM（拒絕未加密／非 Ed25519／多 block／壞 PEM）；以受信任絕對路徑的 OpenSSL CLI 子程序（無 shell、`env_clear`、版本／capability probe）或等價 OpenSSL EVP 做解密與 `pkeyutl -sign -rawin`；公鑰 SPKI 解析與位址推導；簽名 64 bytes；passphrase 只從 Signer Host 的 TTY／繼承 fd／askpass 取得並以 fd／stdin 管線傳子程序，絕不進 argv、環境、日誌、暫存明文檔；檔案權限 regular／owner／mode 0600／拒 symlink；記憶體 zeroize、`mlock` 盡力、`RLIMIT_CORE=0`；金鑰生成／匯入（若含匯入）不落明文。
  - `host/signer`：獨立 `kamino-signer` 執行檔；擁有 signer 設定（socket path、金鑰 path、OpenSSL 路徑、解鎖政策）與金鑰；Unix socket 0700 目錄／0600 socket、peer UID 檢查、請求大小／逾時限制、審計（不含秘密）；只接受 `GetIdentity`／`SignMessage`（保留 provider 欄位，P0 只實作 openssl），不執行查詢、不送交易、不連外網；passphrase 政策依董事長裁決（預設每次 TTY／fd 不快取；若採快取留介面，實作依裁決）；失敗固定錯誤、不洩漏 OpenSSL stderr、子程序逾時終止。
  - 測試：在臨時私有目錄動態產生 Ed25519 加密 PKCS#8 測試金鑰與隨機 passphrase（不提交、不進 fixture）；驗證正確簽名／驗簽、錯 passphrase、未加密 PEM、權限過寬、symlink、OpenSSL 缺失／版本不符（以注入執行檔或環境模擬）、子程序逾時、壞簽名長度、巨大 frame、peer 權限（平台可測者）；每次簽名後無秘密殘留可測；Signer Host 與 CLI 相依隔離測試。
- Done when: 正確路徑簽名驗證成功；所有失敗 fail closed 且零簽名；秘密不輸出；金鑰權限／symlink 測試；Signer Host 可獨立於 CLI 啟動並以 fake client 測試；預設測試不碰真實金鑰／OS keychain；`cargo tree -p kamino-agent-host` 不含 OpenSSL／`openssl-signer`。
- Verify: `cargo test --locked -p kamino-agent-plugin-signer-client -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`

## T4　KLend obligation collateral 計劃插件（擴充 `plugins/klend`）

- Requirements: R3、R4、R5、R6、R7、R9、R10
- Contract: no
- Contract inputs: T1 的 `WriteTarget`／`AmountSpec`／`WriteIntent`、`TransactionPlan`、`CollateralQuote`、`WriteErrorCode`
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/klend/src/**`、`crates/plugins/klend/tests/**`、`fixtures/klend/collateral/**`（公開／合成帳戶資料與 manifest，記錄公開 RPC 來源或合成理由、slot、owner；不含私鑰或 passphrase）
- 內容:
  - 目標讀取與驗證：讀取 obligation、market、reserve、token accounts；驗證 KLend program owner、`Obligation.owner == 確認錢包`、`Obligation.lending_market == --market`、`Reserve.lending_market == --market`、reserve 的 liquidity mint／supply vault／collateral mint／collateral supply vault 與 PDAs（`ReservePdas::derive`）一致；obligation 必須已存在；**絕不建立 `initObligation`**（無 obligation → `ObligationNotFound`／`ObligationInitUnsupported`）；支援任意 wallet／兩個範例市場與 obligations，不硬編碼地址。
  - 金額與 quote：
    - Deposit：輸入 `liquidity_amount` u64 base units；以 reserve `collateral_exchange_rate` 精確定點計算 `minted_collateral = floor(liquidity_amount × collateral_supply / total_liquidity)` 與 `actual_liquidity = ceil(minted_collateral × total_liquidity / collateral_supply) ≤ requested`；quote 顯示 requested、actual、minted、dust、mint／decimals、bounds；拒絕 zero、溢位、超 deposit_limit、無 source ATA 或 source 餘額不足（preflight；simulate 為準）。
    - Withdraw：輸入 collateral cToken base units（或 `--all` = 目前 obligation 對應 reserve 的 `deposited_amount`）；以 `collateral_to_liquidity` floor 計算 expected liquidity；顯示 collateral／liquidity 兩者、decimals、bounds、提取後 projected LTV／health（若可算）；不以 `u64::MAX` 作 CLI 輸入（`--all` 由 Host 解析為明確 deposited amount）；拒絕 zero、溢位、超出 deposited。
  - 指令計劃：建立 canonical `TransactionPlan`：ComputeBudget（參考 SDK 1,000,000 CU；T1/T4 鎖定）、可選 idempotent create-ATA（withdraw destination；rent 顯示）、refresh 每個 obligation 涉及 reserve（deposit／borrow 順序＋目標 reserve；optional oracle accounts；absent placeholder 依 `optional_account`）、`refresh_obligation`（deposit reserves 順序、borrow reserves 順序、referrer token states 若 obligation.referrer 非 default，依 vendor helper 排序）、主 V2 指令（`depositReserveLiquidityAndObligationCollateralV2`／`withdrawObligationCollateralAndRedeemReserveCollateralV2` 完整帳戶順序；P0 optional farm accounts 用 placeholder、`farms_program=FARMS_PROGRAM_ID`）。
  - Fail-closed 前置與模擬結果分類：reserve obsolete／version／emergency；deposit `WorseLtvBlocked`／`NetValueRemainingTooSmall`／`DepositLimitExceeded`／elevation group／obligation deposit slots；withdraw health／LTV 錯誤（`WithdrawTooLarge`、`WithdrawTooSmall`、`MaximumWithdrawValueZero`、`NetValueRemainingTooSmall`、`LiabilitiesBiggerThanAssets`、`WorseLtvThanUnhealthyLtv`、`ObligationCollateralEmpty`、`ObligationInObsoleteReserve`）、reserve 可用流動性（`freely_available_liquidity_amount` 與 `queued_liquidity_amount`）與 `InsufficientLiquidity`、withdrawal cap `WithdrawalCapReached`、queue 情境 `WithdrawQueueRequired`、collateral farm（`reserve.farm_collateral != default` 或 obligation farm user state active stake）→ `CollateralStakedInFarm`；obligation 全部提取且無 borrows 將被關閉 → `ObligationClosed` warning／rent 變更；stale／oracle error／其他 simulate err 映射固定原因。KTX 不支援指定 obligation，P0 不用；若收到 opaque base64 一律拒絕。
  - 所有協議 layout／offset、指令建構、金額換算細節留在此插件，不外洩 host／元件；純函數在插件內部，對外只透過任務狀態機。
- Done when: 固定帳戶資料＋手算向量覆蓋兩個範例 obligation 的 deposit／withdraw plan（有／無 borrows、目標 reserve 已在／未在 obligation、referrer 有／無、oracle 帳戶）；rounding 向量與 dust；每個 fail-closed 條件與錯誤碼；obligation 關閉條件；未知程式／額外指令／錯誤 owner／market／reserve／mint／ATA 拒絕；無 f64、無網路、無真金鑰；既有唯讀 KLend 查詢測試全過。
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

## T5　CLI Host 與 terminal 的抵押品寫入流程（`deposit-collateral`／`withdraw-collateral`）

- Requirements: R1–R12
- Contract: no
- Contract inputs: T1 的寫入資料／狀態機；T2、T3、T4 的任務宣告與實作
- Contract outputs: none
- Depends on: T1、T2、T3、T4
- Files: `crates/plugins/terminal/{src/**,tests/**}`、`crates/host/cli/{src/**,tests/**}`、README 使用說明（最終文件 T6 收斂）
- 內容:
  - terminal：新增 preview 文字／JSON 投影、`WriteReport` 文字／JSON 投影、確認輸入任務（TTY 明確確認；非 TTY／`--json` 兩階段 `--confirm-digest`；拒絕空白／錯誤 digest；prompt 與 stdout 分流）；關閉既有輸出測試回歸。
  - host/cli：新增 `deposit-collateral`、`withdraw-collateral` 命令；目標參數 `--market`、`--obligation`、`--reserve`，金額參數 `--liquidity-base-units`（deposit）／`--collateral-base-units` 或 `--all`（withdraw）；`--wallet` 或唯讀 binding 提供目標錢包；signer socket 設定；`--confirm-digest`；唯讀命令路由／配置完全不變且不碰 signer／tx-submit；表驅動串接 T1 組件、T4 KLend 計劃、T2 交易編譯／送出、T3 signer client；Host 表外管理 RPC 逾時、status 輪詢、同 bytes 重送退避、嘗試上限與虛擬時鐘注入；涵蓋所有 fail-closed 終態、確認過期、signer 不可用／公鑰不符、模擬失敗、送出不明、obligation close；報告不洩漏秘密；寫入流程不修改 binding store。
  - 測試：host wiring 以 scripted 任務斷言順序、值傳遞、單次簽名、不重簽、唯讀命令不初始化寫入任務；acceptance 用 fake signer server + scripted RPC／時間／config 對兩個範例 obligation 做完整離線成功與每個失敗終態；CLI 不讀金鑰掃描（cargo tree／binary symbol／source scan／fake request）；無真網路、真金鑰。
- Done when: `deposit-collateral`／`withdraw-collateral` 全流程離線 acceptance 成功與每個失敗終態可重現；唯讀命令輸出／測試零變化；文字與 JSON 同義；退出碼固定；CLI 不讀金鑰邊界測試通過。
- Verify: `cargo test --locked -p kamino-agent-plugin-terminal -p kamino-agent-host`

## T6　邊界審計、文件與 opt-in 主網模擬 smoke

- Requirements: R1、R2、R10、R11、R12
- Contract: no
- Contract inputs: T1–T5 全部實作
- Contract outputs: none
- Depends on: T5
- Files: `README.md`、`docs/signing/**`（新增金鑰生成、OpenSSL PKCS#8 格式、Signer Host 啟動、socket 權限、passphrase 政策、零化與限制；不含真實金鑰）、`crates/host/cli/tests/mainnet_smoke.rs`（新增主網寫入 **模擬** smoke，與既有唯讀 smoke 分開）、邊界審計測試／腳本（相依樹、binary symbol、原始碼、秘密掃描）
- 內容: README 補 `deposit-collateral`／`withdraw-collateral` 用法、兩個範例 obligation 的市場說明、preview／確認流程、signer socket、OpenSSL 金鑰庫、V2 與 fail-closed 條件、安全限制與主網風險；新增 opt-in `#[ignore]` 主網模擬 smoke（`KAMINO_RUN_MAINNET_SMOKE=1`；只建立未簽交易並 `simulateTransaction`，不讀金鑰、不簽名、不送出；公開錢包／obligation 參數，預設用公開範例；不設價格／延遲 parity 門檻）；跑通 `cargo tree`／binary strings／source scan 測試斷言 CLI 不相依 openssl／金鑰解析器、公開面無秘密欄位；可選 OS 層行程隔離測試文件（strace／fs_usage／獨立 OS 使用者）；協議保留硬體 provider 欄位與錯誤碼（只文件＋enum 預留，不實作）；確認 `cargo test` 預設離線、CI 不跑網路。
- Done when: 文件與實作一致；邊界測試全通過；主網 smoke 只作手動 opt-in 模擬並清楚說明不可簽名；任何真實主網寫入不在測試或 CI 中。
- Verify: `cargo test --locked --workspace --all-targets`；另手動執行文件化的 opt-in 模擬命令（網絡可用時），結果只記錄為觀察，不作發布門檻。

## 驗證深度

- **狀態機**：以 `machine!` 宣告並以表格窮舉 `write-transaction` 授權／執行全部可達狀態與缺格；合併行為等價狀態時保留失敗事件序列；關鍵不變量（單次簽名、不可重簽、確認 digest 綁定、越界回退、未知終態）以 bounded-exhaustive 與變異注入（改 digest、改 market／obligation／reserve／金額、加未知 instruction、重放舊回覆、重複送事件）驗證測試會失敗。
- **交易與協議**：固定／錄製帳戶資料＋手算向量核對 program id、instruction data discriminator、args（`liquidity_amount`／`collateral_amount`）、account metas、PDA、V2 optional farm placeholder、refresh 指令次序與 remaining accounts；deposit rounding（floor collateral、ceil actual liquidity ≤ requested、dust）、withdraw rounding（floor liquidity）、u64 邊界、zero／overflow、LTV／health 限制、liquidity／queue／cap／farm 拒絕；legacy／v0／ALT 序列化與 1,232-byte 邊界向量；不以主網或真實金鑰作預言。
- **金鑰與 signer**：OpenSSL 金鑰只在測試進行時以臨時目錄＋隨機 passphrase 生成，測試後刪除；測試掃描確認 repo 無任何私鑰／passphrase／keypair 檔（`.json` 或 PEM）；fake signer + 真實 Signer Host 隔離測試；CLI 相依樹、binary symbol、source scan、協議請求內容檢查；支援平台可加系統呼叫追蹤，無工具時以獨立 OS 使用者／權限隔離驗證。
- **時間與網路**：所有 RPC、模擬、狀態、signer、時間皆以 scripted double／fake／虛擬時鐘取代；不 sleep、不用真實逾時作正確性預言；主網只允許手動 opt-in 模擬，無真金私鑰、無 OS keychain。
- **閘門**：每個 PR 必跑自己的對應 Verify 與 workspace 閘門（fmt、check --locked、clippy -D warnings、test --workspace --locked）；contract／fixture 變更必須附實際錄製或合成證據與拒絕樣本；不合併測試為綠但做法違反上述規則的 PR。

## PR 拆分、依賴與驗收

| PR | 任務 | 優先 | 範圍與 crate | 依賴（base） | 獨立驗收（PR 必跑） | 風險／注意 |
|---|---|---|---|---|---|---|
| PR1 | T1 | P0 | 共用資料＋task-contract＋`components/write-transaction` 狀態機＋新 crate 骨架＋根 manifest/lock | main | workspace 閘門；狀態機窮舉、public surface、compile_fail；cargo tree CLI 不含 openssl／openssl-signer | contract 先行；只此 PR 改根 manifest |
| PR2 | T2 | P0 | `plugins/solana-tx` 編譯／解析／大小／digest＋`plugins/tx-submit` blockhash／simulate／send／status | PR1 | `cargo test -p kamino-agent-plugin-solana-tx -p kamino-agent-plugin-tx-submit`；交易向量、ALT、1,232 邊界、scripted RPC、只送凍結 bytes | 不引入重型 Solana client；不存私鑰向量；插件內不重試／sleep |
| PR3 | T3 | P0 | `plugins/signer-client`＋`plugins/openssl-signer`＋`host/signer`（`kamino-signer`） | PR1 | `cargo test -p kamino-agent-plugin-signer-client -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`；fake server、動態測試金鑰、權限／錯 passphrase／版本／子程序失敗、CLI 相依不含 OpenSSL | 不在 CLI 相依樹；不提交密鑰；passphrase 政策待裁決 |
| PR4 | T4 | P0 | `plugins/klend` 擴充 KLend obligation collateral deposit／withdraw 計劃、quote、rounding、fail-closed、fixtures | PR1（可與 PR2／PR3 並行） | `cargo test -p kamino-agent-plugin-klend`；兩個範例 obligation 手算向量、farming／queue／cap／health／owner／market 拒絕、V2 帳戶與 refresh、KTX opaque 拒絕 | 不支援 initObligation／farm／queue；帳戶 layout 以 vendor／fixtures 核對 |
| PR5 | T5 | P0 | terminal preview／確認／report＋CLI host `deposit-collateral`／`withdraw-collateral` 完整離線流程 | PR1、PR2、PR3、PR4 | `cargo test -p kamino-agent-plugin-terminal -p kamino-agent-host`；全流程 acceptance、唯讀零回歸、CLI 不讀金鑰掃描、fail-closed 終態 | 先令寫入框架可重用於兩個操作；不改 binding store |
| PR6 | T6 | P0 | 文件、signer 邊界審計、opt-in 主網模擬 smoke、hardware provider 預留 | PR5 | workspace 閘門；邊界掃描；手動 opt-in 模擬命令 | 不實作真主網寫入測試；無密鑰入庫 |

**執行順序**：PR1 先合併；PR2、PR3、PR4 可在 PR1 後並行；PR5 等 PR1–PR4 合併後整合並驗收兩個操作的完整寫入流程；PR6 在 PR5 後完成文件／審計／smoke。任何 PR 不得順帶改版本號或修改已批准計劃條款；修訂先寫 `amendments.md`。

## 不在本次 P0 的未來項目

| 項目 | 狀態 |
|---|---|
| `initObligation`（建立新 obligation） | 待董事長決定是否 P1；需 `owner_user_metadata`、tag／id／seed 驗證、租金／PDA；P0 不建立 |
| 提款以 underlying liquidity base units 指定 | 待董事長決定（選項 B）；需定義 conversion／rounding 方向與 bounds |
| Earn Vault withdraw、Farms stake／unstake／withdraw-unstaked、Liquidity withdraw-all、KLend reserve 單純 cToken redemption | 已由 P0 移出；日後可重用同一交易／signer 框架另案設計 |
| KLend 提款佇列 enqueue／cancel／withdraw queued、collateral farm unstake／harvest | 不在本次範圍；P0 fail closed |
| KTX adapter（若未來 API 支援 obligation 並能解碼對照 canonical plan） | 只評估；P0 不簽 KTX opaque |
| 硬體錢包 provider 實作 | 協議 reserved；是否實作待董事長決定 |
