# Kamino Agent Plugin｜KLend Obligation 抵押品交易工程任務（草案）

配合 `20261218T1825Z-withdraw-stake-transactions` 架構草案。此為設計估算，未派工、未實作；所有 T／PR 編號只在本計劃內使用。P0 首版只做 KLend obligation 的 collateral deposit（抵押品注入）與 collateral withdraw（抵押品提取），支援任何已綁定錢包與既有 wallet-owned obligation；`deposit-collateral` 在目標 market 沒有 wallet-owned obligation 時可於同一交易自動建立 Vanilla obligation，`withdraw-collateral` 永不建立 obligation。

董事長已於 2026-12-18 定案所有選項：獨立本地 Signer Host＋Unix socket（A）；Signer Host 記憶體快取解鎖、idle timeout／lock／零化（B）；P0 支援 `initObligation`（僅零 obligation market、preview 明示建立與 rent、二次確認）；withdraw 輸入 collateral cToken base units＋`--all`（A）；P0 只允許手動 opt-in 主網模擬、不允許真主網寫入（A）；硬體錢包只預留 protocol provider 欄位與錯誤碼（不實作）。本計劃據此定稿；未經董事長批准不開始實作，不改 main、不改版本號。

## 工程次序與依賴

T1 集中定義共用資料、契約、狀態機與所有新 crate 骨架並鎖定依賴（只 T1 改根 `Cargo.toml`／`Cargo.lock`），之後 T2（solana-tx＋tx-submit）、T3（signer 三件組）、T4（KLend collateral 插件）可並行。T5 組裝完整 CLI／terminal 寫入流程（依賴 T1–T4）。T6 做邊界審計、文件與 opt-in 主網模擬 smoke（依賴 T5）。所有預設測試離線、不連網、不用真金鑰；公開介面以 compile_fail 與 allowlist 測試守住。

| 需求 | 實作與驗證任務 | 獨立判定依據 |
|---|---|---|
| R1 | T1、T5、T6 | 唯讀命令零回歸；範圍外操作、非 mainnet 與 P0 真主網寫入在讀取 signer 前拒絕 |
| R2 | T1、T3、T5、T6 | CLI 相依樹／符號／原始碼無 OpenSSL／金鑰解析／control socket；秘密不入設定、日誌、輸出、args、env、fixture；Signer Host 快取生命週期 |
| R3 | T1、T4、T5 | preview 欄位（含 existing／create new＋PDA/tag/id/rent）、確認 digest、改目標／金額／create 決策／過期／取消拒簽；文字與 JSON 同義 |
| R4 | T1、T4、T5 | deposit requested → minted collateral floor → actual liquidity ceil ≤ requested；withdraw collateral → liquidity floor；零／溢位／u64 邊界；無 f64 |
| R5 | T1、T4、T5 | 示例錢包兩個既有 obligation 走 existing 路徑不建立；無 obligation 錢包完整掃描 0 個才建立 Vanilla tag=0/id=0；`--obligation` 必須存在；多 obligation 要求指定；掃描失敗不當 0；withdraw 永不建立 |
| R6 | T1、T2、T4、T5 | V2 指令、refresh 次序、新建路徑 `initUserMetadata`（如需）→`initObligation`→refresh→deposit 同交易原子完成、帳戶順序、PDA／tag／id、args、compute budget、rent、ATA、1,232-byte 限制；未知程式／額外指令／KTX opaque 拒絕 |
| R7 | T1、T2、T5 | 簽名前模擬；init 失敗／rent 不足／PDA 已佔用／health／LTV、liquidity、queue／cap、farm stake、stale／emergency、bounds 全部 fail closed 不簽名 |
| R8 | T1、T3、T5 | signer 只收 message bytes、回簽名＋公鑰；本地驗簽；公鑰等於確認錢包；單次簽名；SignerLocked／provider 預留錯誤碼 |
| R9 | T1、T2、T5 | 凍結 signed bytes；只重送同 bytes；先查 status；不重簽；unknown／expired 終態；obligation 建立／關閉報告 |
| R10 | T1–T6 | 預設全離線、scripted double、執行時生成測試金鑰；opt-in 僅主網模擬；P0 無真主網寫入 |
| R11 | T1、T5、T6 | 五層依賴／public surface／表驅動；binding store 與既有唯讀路徑不變 |
| R12 | T1、T5、T6 | WriteReport 文字／JSON 同義、固定錯誤碼、obligationAction／rent 記錄、不洩漏、不 panic |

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
  - `data/shared`：`WriteOperation::{DepositCollateral, WithdrawCollateral}`、`WriteIntent`、`AmountSpec::{LiquidityBaseUnits(u64), CollateralBaseUnits(u64), AllCollateral}`、`WriteTarget::{KlendObligation { market, obligation }, KlendReserve { reserve, liquidity_mint }}`、`ObligationResolution::{UseExisting { address }, CreateNew { pda, tag: u8, id: u8, create_user_metadata: bool }}`、`ObligationSnapshot`、`ReserveSnapshot`、`CollateralQuote`（deposit requested／actual／minted；withdraw collateral／expected liquidity／bounds；projected LTV 若可算）、`RentEstimate`（lamports、bytes、slot）、`FeeBound`、`SignerPublicKey`、`SignerSocketPath`、`SignerIdentity`（含 provider enum）、`TransactionPlan`、`InstructionPlan`、`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignedTransaction`、`SimulationOutcome`、`WriteReport`（含 obligationAction／createdObligation／createdUserMetadata／rent）、`WriteStatus`、`WriteErrorCode`、`ConfirmationDigest`、`Preview`、signer protocol／control protocol 純資料（control 型別只供 Signer Host，不進 CLI-facing exports）。欄位私有、具名建構子、拒絕不洩漏原文。
  - `task-contract`：新增 `TaskKind::{ValidateWriteIntent, ConfirmWriteIntent, DiscoverKlendObligations, ReadObligationTarget, PlanKlendObligationInit, PlanKlendDepositCollateral, PlanKlendWithdrawCollateral, CompileTransaction, SimulateTransaction, SignMessage, SubmitTransaction, CheckSignatureStatus, ProjectWriteOutput}`（或 T1 等價命名）與 `WriteAuthority::{SignExactDigest, ExternalTransactionBroadcast}`；`HostExclusiveSharedWrite` 仍只給 binding store。
  - `components/write-transaction`：以 `machine!` 宣告並實作意圖驗證／確認任務與執行任務（`architecture.md` §6.4）；確認 digest 包含 obligation action、PDA、tag/id、create_user_metadata、rent bounds；純函數只讀 data；不得命名插件或 host；bounded-exhaustive、digest 變異（existing↔create）、single-sign、不重簽、obligation 建立／關閉警告測試；`public_surface.rs`＋compile_fail doctest。
  - 根 manifest：新增上述 workspace members 與依賴；新增依賴限於簽名驗簽／橢圓曲線（必要時）、SHA-256、Base64、OpenSSL binding（只 `plugins/openssl-signer`）、必要之 Solana 公鑰／PDA／訊息基本型別；**openssl 不得加入 `host/cli`、`plugins/signer-client`、`components/write-transaction`**；版本由 T1 鎖定並記錄。所有 crate 沿用 workspace version（不改版本號）。
  - `host/signer` 只宣告 `kamino-signer` binary 與 Signer Host 任務表／解鎖狀態機骨架，依賴 data、task-contract、kernel、`plugins/openssl-signer`，不依賴 `host/cli`。
- Done when: 所有新宣告可從 crate 外匯入；既有 crate 編譯與測試全過；`cargo tree -p kamino-agent-host` 不含 `openssl-signer`／`openssl`；狀態機窮舉與 public surface 測試通過；無秘密欄位型別進入 CLI-facing data；control protocol 型別不能從 CLI crate 匯入。
- Verify: `cargo fmt --all -- --check && cargo check --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## T2　Solana 交易編譯與 RPC／送出共用插件（`plugins/solana-tx` + `plugins/tx-submit`）

- Requirements: R5、R6、R7、R8、R9、R10
- Contract: no
- Contract inputs: T1 的 `TransactionPlan`／`InstructionPlan`／`UnsignedMessage`／`SignedTransaction`／`SimulationOutcome` 與 RPC 回答分類
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/solana-tx/**`、`crates/plugins/solana-tx/tests/**`、`fixtures/transactions/**`（只公開交易／公開金鑰向量，絕不含私鑰或 passphrase）；`crates/plugins/tx-submit/**`、`crates/plugins/tx-submit/tests/**`、`fixtures/rpc/**`（公開錄製／合成，不含秘密）
- 內容:
  - `solana-tx`：canonical instruction／account meta 序列化、legacy／v0 message 編譯（含 ComputeBudget、initUserMetadata／initObligation 指令承載、ATA create 指令）、ALT 解析與解壓縮、1,232-byte 大小檢查、signer 排序與 fee payer 驗證、signature digest、message 反序列化（供 KTX adapter 或 debug 對照）、簽名組裝與驗簽；拒絕未知版本、重複帳戶衝突、超長 data、超限帳戶、缺 signer、未知程式。純函數在插件內部，對外只透過任務狀態機。
  - `tx-submit`：注入式 `SolanaRpcTransport`，封裝 `getLatestBlockhash`（明確 commitment）、`simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`）、`sendTransaction`（只收凍結 signed bytes）、`getSignatureStatuses`、`getBlockHeight`、`getMinimumBalanceForRentExemption`（preview rent 查詢；1032／3344 bytes 等）、`getFeeForMessage`（如需）；mainnet-only、非 mainnet 零請求；429／5xx／timeout／connection error／JSON-RPC error／duplicate-already processed／未知 status 分類；不在插件內 sleep、重試、輪詢或退避（Host 排程在表外）。
- Done when: 固定向量 legacy/v0/ALT 往返一致；1,232 邊界、超限、壞 base64、未知程式、額外 instruction、錯誤 signer 拒絕；scripted 傳輸覆蓋全部 R7／R9 回應分類、rent 查詢成功／失敗、零請求非 mainnet、錯誤不變空成功、重送僅接受同一 signed bytes；無真網路。
- Verify: `cargo test --locked -p kamino-agent-plugin-solana-tx -p kamino-agent-plugin-tx-submit`

## T3　Signer 協議、OpenSSL 插件與獨立 Signer Host（`plugins/signer-client` + `plugins/openssl-signer` + `host/signer`）

- Requirements: R2、R3、R7、R8、R10
- Contract: no
- Contract inputs: T1 的 signer protocol／control protocol 純資料、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignerIdentity`、provider enum；`plugins/openssl-signer` 的任務宣告
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/signer-client/**`、`crates/plugins/signer-client/tests/**`；`crates/plugins/openssl-signer/**`、`crates/plugins/openssl-signer/tests/**`；`crates/host/signer/**`、`crates/host/signer/tests/**`
- 內容:
  - `signer-client`：sign socket（Unix domain socket）協議 client（長度前綴／版本協商、frame 上限、逾時、`GetIdentity`、`SignMessage` 只送完整未簽 message bytes、digest、network=mainnet-beta、request id、回應解析、固定錯誤碼含 `SignerLocked`、`SignerProviderUnsupported`、`HardwareSignerUnavailable`）；**不得依賴 openssl、openssl-signer、任何 PEM／金鑰解析、金鑰路徑欄位、passphrase 型別或 control socket／Unlock client**；fake signer server 測試正常、未知版本、惡意 frame、逾時、斷線、拒絕、公鑰不符、錯誤簽名長度、locked 狀態、未支援 provider，斷言請求不含檔案路徑、私鑰、passphrase 或環境值。
  - `openssl-signer`：只支援 Ed25519 PKCS#8 v1 加密 PEM（拒絕未加密／非 Ed25519／多 block／壞 PEM）；在 Signer Host 行程內以 **OpenSSL EVP library**（Rust `openssl` crate 或等價 FFI；僅此插件連結，CLI 不連結）解密並取得 `EVP_PKEY`、以 SPKI／raw public key 驗公鑰、以 EVP Ed25519 one-shot raw sign 簽完整 message bytes 輸出 64 bytes；OpenSSL 版本／能力 probe、失敗固定錯誤不回顯 OpenSSL stderr；passphrase 由 unlock client 提供，經 Signer Host 解密後立即 zeroize；金鑰快取狀態：`Locked`／`Unlocked`（EVP_PKEY 於記憶體，zeroize／mlock 盡力、`RLIMIT_CORE=0`）、idle timeout 預設 300 秒可設定、explicit lock、SIGTERM／SIGINT、金鑰檔變更即 lock；失敗解鎖計數／冷卻；金鑰檔權限 regular／owner／mode 0600／拒 symlink；不寫明文金鑰／passphrase 到磁碟／env／argv／日誌；金鑰生成／匯入不落明文。
  - `host/signer`：獨立 `kamino-signer` 執行檔（`kamino-agent-host-signer`）；子命令 `serve`／`unlock`／`lock`／`status`；擁有 signer 設定（sign socket、control socket、金鑰路徑、公開金鑰、idle timeout、OpenSSL 路徑）；sign socket 只接受 `GetIdentity`／`SignMessage`；control socket 只接受 `Unlock`／`Lock`／`Status`（僅 `kamino-signer` unlock/lock/status client 使用）；兩個 socket 均在 0700 目錄、0600 socket、peer UID 檢查、frame 大小／逾時；`unlock` client 從 `/dev/tty` 無 echo 或繼承數字 fd（`--passphrase-fd N`）讀 passphrase，經 control socket 送 `Unlock` frame，兩端立即 zeroize；`serve` 啟動為 `Locked`；`GetIdentity` 在 locked 可回公開金鑰／provider；`SignMessage` 在 locked 回 `SignerLocked`；unlock 成功驗公鑰等於設定值才快取；idle timeout 只在成功簽名後重置；lock 清除 EVP_PKEY／zeroize；審計事件不含秘密；`provider=openssl` P0 實作，`hardware` 欄位／錯誤碼預留但不實作；不執行查詢、不送交易、不連外網。
  - 測試：在臨時私有目錄執行時動態產生 Ed25519 加密 PKCS#8 測試金鑰與隨機 passphrase（不提交、不進 fixture）；驗證正確解密／簽名／驗簽、錯 passphrase、未加密 PEM、權限過寬、symlink、OpenSSL 缺失／版本不符（以注入埠或替代庫模擬）、壞簽名長度、巨大 frame、peer 權限（平台可測者）；unlock→sign→idle timeout→locked→`SignerLocked`、explicit lock、SIGTERM、失敗次數限制、金鑰替換、公鑰不符；zeroize buffer 單元測試；provider pre-reserve roundtrip；Signer Host 與 CLI 相依隔離測試（`cargo tree`、binary symbol、source scan）。
- Done when: 正確路徑簽名驗證成功；所有失敗 fail closed 且零簽名；秘密不輸出；金鑰權限／symlink／快取生命週期測試；Signer Host 可獨立於 CLI 啟動並以 fake client／control client 測試；預設測試不碰真實金鑰／OS keychain；`cargo tree -p kamino-agent-host` 不含 OpenSSL／`openssl-signer`，且 CLI-facing 型別不含 control protocol。
- Verify: `cargo test --locked -p kamino-agent-plugin-signer-client -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`

## T4　KLend obligation 發現、collateral 計劃插件（擴充 `plugins/klend`）

- Requirements: R3、R4、R5、R6、R7、R9、R10
- Contract: no
- Contract inputs: T1 的 `WriteTarget`／`AmountSpec`／`ObligationResolution`／`WriteIntent`、`TransactionPlan`、`CollateralQuote`、`RentEstimate`、`WriteErrorCode`
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/klend/src/**`、`crates/plugins/klend/tests/**`、`fixtures/klend/collateral/**`（公開／合成帳戶資料與 manifest，記錄公開 RPC 來源或合成理由、slot、owner；不含私鑰或 passphrase）
- 內容:
  - 目標探索與驗證：讀取 market、obligation、reserve、token accounts、UserMetadata；驗證 KLend program owner、`Obligation.owner == 確認錢包`、`Obligation.lending_market == --market`、`Reserve.lending_market == --market`、reserve PDAs（`ReservePdas::derive`）；`--obligation` 指定時必須存在（不存在 `ObligationNotFound`，不自動在其地址建立）；未指定時以 KLend program id + wallet owner + market filter 做完整 account scan（沿用 live RPC 完整回傳與 context slot 保證）：完整 0 個 → `deposit` 規劃 `CreateNew`；恰 1 個 → `UseExisting`；>1 個 → `MultipleObligationsInMarket`；掃描失敗／截斷／缺 slot／任一解碼失敗 → `ObligationDiscoveryIncomplete`，不算 0；`withdraw` 0 個即拒絕（永不建立）。示例錢包兩個 market 各一 obligation 走 existing 路徑，不建立新 obligation。支援任意 wallet／不硬編碼地址。
  - 新建 obligation 計劃：只支援 Vanilla `tag=0, id=0, seed1=seed2=Pubkey::default()`；推導 `obligation_pda = find_program_address([&[0u8], &[0u8], owner, market, default, default], KLEND_PROGRAM_ID)`、`user_metadata_pda = find_program_address([b"user_meta", owner], KLEND_PROGRAM_ID)`；檢查 PDA 不存在（已存在 → `ObligationPdaOccupied`）；檢查 UserMetadata 存在／解碼／owner（不存在則 plan `initUserMetadata`，`user_lookup_table=Pubkey::default()`、optional referrer 佔位、rent sysvar、system program；毀損／不符 → `UserMetadataInvalid`）；不接受指定 tag／id／seed（CLI 不提供此類參數）。
  - Rent：對 `USER_METADATA_SIZE+8 = 1032`（如需要）與 `OBLIGATION_SIZE+8 = 3344` bytes 透過 Host 查 `getMinimumBalanceForRentExemption`（記錄 slot）；preview 顯示 rent 明細、合計、錢包 SOL 餘額；rent 查詢失敗 → `RentEstimateUnavailable`（不默認 0）；SOL 不足 → `InsufficientRentBalance`；rent 值綁入 bounds／確認 digest。
  - 金額與 quote：
    - Deposit：輸入 `liquidity_amount` u64 base units；以 reserve exchange rate 精確定點計算 `minted_collateral = floor(liquidity_amount × collateral_supply / total_liquidity)` 與 `actual_liquidity = ceil(minted_collateral × total_liquidity / collateral_supply) ≤ requested`；quote 顯示 requested、actual、minted、dust、mint／decimals、bounds；拒絕 zero、溢位、超 deposit_limit、無 source ATA 或 source 餘額不足（preflight；simulate 為準）。
    - Withdraw：輸入 collateral cToken base units（`--all` 解析為目前 obligation 對應 reserve 的 `deposited_amount`）；以 `collateral_to_liquidity` floor 計算 expected liquidity；顯示 collateral／liquidity 兩者、decimals、bounds、projected LTV／health（若可算）；不以 `u64::MAX` 作 CLI 輸入；拒絕 zero、溢位、超出 deposited。
  - 指令計劃：建立 canonical `TransactionPlan`：ComputeBudget（參考 SDK 1,000,000 CU；T1/T4 鎖定）；新建 obligaton 時依序加 `initUserMetadata`（如需；accounts：owner、fee_payer、user_metadata PDA writable、optional referrer placeholder、rent sysvar、system program；args user_lookup_table=default）、`initObligation`（accounts：obligation_owner、fee_payer、obligation PDA writable、lending_market、seed1_account=default、seed2_account=default、owner_user_metadata、rent sysvar、system program；args tag=0/id=0）；可選 idempotent create-ATA（withdraw destination）；refresh 每個 obligation 涉及 reserve（deposit／borrow 順序＋目標 reserve；optional oracle accounts；absent placeholder）；`refresh_obligation`（deposit reserves 順序、borrow reserves 順序、referrer token states 若 obligation.referrer 非 default；新建 obligation 空 remaining accounts）；主 V2 指令（`depositReserveLiquidityAndObligationCollateralV2`／`withdrawObligationCollateralAndRedeemReserveCollateralV2` 完整帳戶順序；optional farm accounts 用 placeholder、`farms_program=FARMS_PROGRAM_ID`）。新建 obligation 路徑全部在同一交易；若大小超 1,232 bytes 加已驗證 LUT 仍超限即 `TransactionTooLarge`，不拆交易。
  - Fail-closed 前置與模擬結果分類：reserve obsolete／version／emergency；deposit `WorseLtvBlocked`／`NetValueRemainingTooSmall`／`DepositLimitExceeded`／elevation group／obligation deposit slots；新建失敗（PDA occupied、UserMetadata 衝突／毀損、rent 不足、simulate err）；withdraw health／LTV 錯誤（`WithdrawTooLarge`、`WithdrawTooSmall`、`MaximumWithdrawValueZero`、`NetValueRemainingTooSmall`、`LiabilitiesBiggerThanAssets`、`WorseLtvThanUnhealthyLtv`、`ObligationCollateralEmpty`、`ObligationInObsoleteReserve`）、reserve 可用流動性（`freely_available_liquidity_amount` 與 `queued_liquidity_amount`）與 `InsufficientLiquidity`、withdrawal cap `WithdrawalCapReached`、queue 情境 `WithdrawQueueRequired`、collateral farm（`reserve.farm_collateral != default` 或 obligation farm user state active stake）→ `CollateralStakedInFarm`；obligation 全部提取且無 borrows 將被關閉 → `ObligationClosed` warning／rent 變更；stale／oracle error／其他 simulate err 映射固定原因。KTX 不支援指定 obligation，P0 不用；若收到 opaque base64 一律拒絕。
  - 所有協議 layout／offset、指令建構、金額換算、obligation 推導細節留在此插件，不外洩 host／元件；純函數在插件內部，對外只透過任務狀態機。
- Done when: 固定帳戶資料＋手算向量覆蓋兩個示例 obligation 的 existing deposit／withdraw plan（有／無 borrows、目標 reserve 已在／未在 obligation、referrer 有／無、oracle 帳戶）；account scan 0／1／多／失敗、`--obligation` 不存在／owner／market、PDA 已佔用、UserMetadata 存在／不存在／毀損；無 obligation 錢包的新建 plan 完整指令次序／accounts／args／rent／原子性；rounding 向量與 dust；每個 fail-closed 條件與錯誤碼；obligation 關閉條件；未知程式／額外指令／錯誤 owner／market／reserve／mint／ATA 拒絕；無 f64、無網路、無真金鑰；existing 路徑絕不出現 initUserMetadata／initObligation；既有唯讀 KLend 查詢測試全過。
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

## T5　CLI Host 與 terminal 的抵押品寫入流程（`deposit-collateral`／`withdraw-collateral`）

- Requirements: R1–R12
- Contract: no
- Contract inputs: T1 的寫入資料／狀態機；T2、T3、T4 的任務宣告與實作
- Contract outputs: none
- Depends on: T1、T2、T3、T4
- Files: `crates/plugins/terminal/{src/**,tests/**}`、`crates/host/cli/{src/**,tests/**}`、README 使用說明（最終文件 T6 收斂）
- 內容:
  - terminal：新增 preview 文字／JSON 投影（明示 existing obligation 或 will-create obligation＋PDA／tag=0/id=0／create UserMetadata、rent 明細、SOL 餘額）、`WriteReport` 文字／JSON 投影、確認輸入任務（TTY 明確確認；非 TTY／`--json` 兩階段 `--confirm-digest`；拒絕空白／錯誤 digest；prompt 與 stdout 分流）；關閉既有輸出測試回歸。
  - host/cli：新增 `deposit-collateral`、`withdraw-collateral` 命令；目標參數 `--market`、可選 `--obligation`、`--reserve`，金額參數 `--liquidity-base-units`（deposit）／`--collateral-base-units` 或 `--all`（withdraw）；`--wallet` 或唯讀 binding 提供目標錢包；signer sign socket 設定；`--confirm-digest`；不提供 `--obligation-id`／`--obligation-tag`／真主網送出；唯讀命令路由／配置完全不變且不碰 signer／tx-submit；表驅動串接 T1 組件、T4 KLend 發現／計劃、T2 交易編譯／送出／rent、T3 signer client；Host 表外管理 RPC 逾時、status 輪詢、同 bytes 重送退避、嘗試上限與虛擬時鐘注入；涵蓋 existing 與 create 兩種 deposit、withdraw、所有 fail-closed 終態、確認過期、signer locked／不可用／公鑰不符、模擬失敗、送出不明、obligation close；報告不洩漏秘密；寫入流程不修改 binding store。
  - 測試：host wiring 以 scripted 任務斷言順序、值傳遞、單次簽名、不重簽、唯讀命令不初始化寫入任務；acceptance 用 fake signer server + scripted RPC／時間／config 覆蓋：(a) 示例錢包兩個既有 obligation 的 existing deposit／withdraw（斷言無 init instructions）；(b) 無 obligation 錢包的新建 deposit（UserMetadata 存在／不存在兩例，rent 明示，建立成功與模擬失敗回滾）；(c) 多 obligation 未指定、`--obligation` 不存在、掃描失敗、PDA occupied、SOL 不足、withdraw 0 obligation；(d) 每個 fail-closed 終態；CLI 不讀金鑰掃描（cargo tree／binary symbol／source scan／fake request／control socket 不在 CLI）；無真網路、真金鑰。
- Done when: `deposit-collateral`（existing 與 create）／`withdraw-collateral` 全流程離線 acceptance 成功與每個失敗終態可重現；示例錢包兩個既有 obligation 不走建立新 obligation；無 obligation 錢包只在完整掃描 0 且 preview／確認後建立；唯讀命令輸出／測試零變化；文字與 JSON 同義；退出碼固定；CLI 不讀金鑰邊界測試通過。
- Verify: `cargo test --locked -p kamino-agent-plugin-terminal -p kamino-agent-host`

## T6　邊界審計、文件與 opt-in 主網模擬 smoke

- Requirements: R1、R2、R10、R11、R12
- Contract: no
- Contract inputs: T1–T5 全部實作
- Contract outputs: none
- Depends on: T5
- Files: `README.md`、`docs/signing/**`（新增金鑰生成、OpenSSL PKCS#8 格式、Signer Host serve／unlock／lock／status、control socket 權限、passphrase 政策、idle timeout／零化與限制；不含真實金鑰）、`crates/host/cli/tests/mainnet_smoke.rs`（新增主網寫入 **模擬** smoke，與既有唯讀 smoke 分開）、邊界審計測試／腳本（相依樹、binary symbol、原始碼、秘密掃描）
- 內容: README 補 `deposit-collateral`／`withdraw-collateral` 用法、兩個範例 obligation 市場說明、既有 obligation vs 自動建立 Vanilla obligation 的選擇規則／preview／rent／atomic same-tx、`initUserMetadata` 如需要、V2 與 fail-closed 條件、Signer Host 快取解鎖生命週期、安全限制；新增 opt-in `#[ignore]` 主網 **模擬** smoke（`KAMINO_RUN_MAINNET_SMOKE=1`；只建立未簽交易並 `simulateTransaction`，不讀金鑰、不簽名、不送出；公開錢包／obligation／market／reserve 參數，預設用公開範例；不設價格／延遲 parity 門檻）；**不提供 P0 真主網寫入流程或測試**；跑通 `cargo tree`／binary strings／source scan 測試斷言 CLI 不相依 openssl／金鑰解析器／control socket client、公開面無秘密欄位；可選 OS 層行程隔離測試文件（strace／fs_usage／獨立 OS 使用者）；protocol provider enum 預留 hardware 與錯誤碼（只文件＋enum，不實作）；確認 `cargo test` 預設離線、CI 不跑網路。
- Done when: 文件與實作一致；邊界測試全通過；主網 smoke 只作手動 opt-in 模擬並清楚說明不可簽名、P0 不可真送出；任何真實主網寫入不在測試或 CI 中；無密鑰入庫。
- Verify: `cargo test --locked --workspace --all-targets`；另手動執行文件化的 opt-in 模擬命令（網絡可用時），結果只記錄為觀察，不作發布門檻。

## 驗證深度

- **狀態機**：以 `machine!` 宣告並以表格窮舉 `write-transaction` 授權／執行全部可達狀態與缺格；合併行為等價狀態時保留失敗事件序列；關鍵不變量（單次簽名、不可重簽、確認 digest 綁定、existing↔create 變異、越界回退、未知終態）以 bounded-exhaustive 與變異注入（改 digest、改 market／obligation／create 旗標／金額、加未知 instruction、重放舊回覆、重複送事件）驗證測試會失敗；Signer Host `Locked`／`Unlocked`（unlock、sign 刷新 idle、timeout、lock、失敗計數、key 變更）以表格窮舉與可注入計時器測試。
- **交易與協議**：固定／錄製帳戶資料＋手算向量核對 program id、instruction data discriminator、args（`liquidity_amount`／`collateral_amount`；`InitObligationArgs{tag,id}`）、account metas、PDA（obligation、user_metadata、reserve PDAs、lending market authority）、V2 optional farm placeholder、refresh 指令次序與 remaining accounts、新建 obligation 的 initUserMetadata／initObligation 帳戶與 rent；deposit rounding（floor collateral、ceil actual liquidity ≤ requested、dust）、withdraw rounding（floor liquidity）、u64 邊界、zero／overflow、LTV／health 限制、liquidity／queue／cap／farm 拒絕、obligation 關閉；legacy／v0／ALT 序列化與 1,232-byte 邊界向量；不以主網或真實金鑰作預言。
- **金鑰與 signer**：OpenSSL 金鑰只在測試進行時以臨時目錄＋隨機 passphrase 生成，測試後刪除；測試掃描確認 repo 無任何私鑰／passphrase／keypair 檔（`.json` 或 PEM）；fake signer + 真實 Signer Host 隔離測試；CLI 相依樹、binary symbol、source scan、協議請求內容檢查、control socket 不在 CLI；支援平台可加系統呼叫追蹤，無工具時以獨立 OS 使用者／權限隔離驗證。
- **時間與網路**：所有 RPC、模擬、狀態、signer 解鎖逾時、時間皆以 scripted double／fake／虛擬時鐘取代；不 sleep、不用真實逾時作正確性預言；主網只允許手動 opt-in 模擬，無真金私鑰、無 OS keychain、P0 不真送出。
- **閘門**：每個 PR 必跑自己的對應 Verify 與 workspace 閘門（fmt、check --locked、clippy -D warnings、test --workspace --locked）；contract／fixture 變更必須附實際錄製或合成證據與拒絕樣本；不合併測試為綠但做法違反上述規則的 PR。

## PR 拆分、依賴與驗收

| PR | 任務 | 優先 | 範圍與 crate | 依賴（base） | 獨立驗收（PR 必跑） | 風險／注意 |
|---|---|---|---|---|---|---|
| PR1 | T1 | P0 | 共用資料＋task-contract＋`components/write-transaction` 狀態機＋新 crate 骨架＋根 manifest/lock | main | workspace 閘門；狀態機窮舉、public surface、compile_fail；cargo tree CLI 不含 openssl／openssl-signer；control protocol 不外洩 | contract 先行；只此 PR 改根 manifest |
| PR2 | T2 | P0 | `plugins/solana-tx` 編譯／解析／大小／digest＋`plugins/tx-submit` blockhash／simulate／send／status／rent | PR1 | `cargo test -p kamino-agent-plugin-solana-tx -p kamino-agent-plugin-tx-submit`；交易向量、ALT、1,232 邊界、scripted RPC、rent、只送凍結 bytes | 不引入重型 Solana client；不存私鑰向量；插件內不重試／sleep |
| PR3 | T3 | P0 | `plugins/signer-client`＋`plugins/openssl-signer`＋`host/signer`（`kamino-signer`：serve／unlock／lock／status、EVP 快取解鎖） | PR1 | `cargo test -p kamino-agent-plugin-signer-client -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`；fake server、動態測試金鑰、權限／錯 passphrase／版本失敗、unlock／idle timeout／lock／zeroize、provider 預留、CLI 相依不含 OpenSSL／control | 不在 CLI 相依樹；不提交密鑰；passphrase 不落地；快取窗口風險已文件化 |
| PR4 | T4 | P0 | `plugins/klend` 擴充 obligation discovery／target selection、KLend collateral deposit／withdraw 計劃、新建 Vanilla obligation、rent、rounding、fail-closed、fixtures | PR1（可與 PR2／PR3 並行） | `cargo test -p kamino-agent-plugin-klend`；示例 obligation existing 路徑（無 init）、無 obligation 建立 plan（initUserMetadata／initObligation／refresh／deposit 次序與 accounts）、scan 0／1／多／失敗、PDA occupied、UserMetadata、rent、rounding、farming／queue／cap／health／owner／market 拒絕、KTX opaque 拒絕 | 不支援指定 tag/id／farm／queue；帳戶 layout 與建立流程以 vendor／fixtures 核對；同交易原子，不拆 |
| PR5 | T5 | P0 | terminal preview／確認／report＋CLI host `deposit-collateral`／`withdraw-collateral` 完整離線流程 | PR1、PR2、PR3、PR4 | `cargo test -p kamino-agent-plugin-terminal -p kamino-agent-host`；全流程 acceptance（示例 existing 不建立、無 obligation 建立、各 fail-closed）、唯讀零回歸、CLI 不讀金鑰掃描 | 先令寫入框架可重用於兩個操作；不改 binding store；P0 無真主網送出 |
| PR6 | T6 | P0 | 文件、signer 邊界審計、opt-in 主網模擬 smoke、hardware provider 預留 | PR5 | workspace 閘門；邊界掃描；手動 opt-in 模擬命令（不簽名／不送出） | 不實作真主網寫入測試或流程；無密鑰入庫 |

**執行順序**：PR1 先合併；PR2、PR3、PR4 可在 PR1 後並行；PR5 等 PR1–PR4 合併後整合並驗收兩個操作的完整寫入流程；PR6 在 PR5 後完成文件／審計／smoke。任何 PR 不得順帶改版本號或修改已批准計劃條款；修訂先寫 `amendments.md`。

## 不在本次 P0 的未來項目

| 項目 | 狀態 |
|---|---|
| 指定 obligation id／tag／seed 或同一 market 建立第二個 obligation | P0 不支援；自動建立僅限完整掃描 0 個 obligation 的 Vanilla tag=0/id=0；未來 P1／另案 |
| 以 underlying liquidity base units 指定 withdraw | 董事長定案 P0 用 collateral cToken base units＋`--all`；未來另案 |
| 真實主網寫入 | P0 只允許手動 opt-in 主網模擬；真寫入須日後另行批准 |
| 硬體錢包 provider 實作 | protocol 欄位與錯誤碼已預留；P0 不實作 |
| Earn Vault withdraw、Farms stake／unstake／withdraw-unstaked、Liquidity withdraw-all、KLend reserve 單純 cToken redemption | 已由 P0 移出；日後可重用同一交易／signer 框架另案設計 |
| KLend 提款佇列 enqueue／cancel／withdraw queued、collateral farm unstake／harvest、borrow／repay／leverage | 不在本次範圍；P0 fail closed |
| KTX adapter（若未來 API 支援 obligation 並能解碼對照 canonical plan） | 只評估；P0 不簽 KTX opaque |
| KLend V1 指令 | P0 只建 V2；V1 只作對照／向量，不簽 |
