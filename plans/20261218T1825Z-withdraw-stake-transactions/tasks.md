# Kamino Agent Plugin｜Withdraw 與 Stake 交易工程任務（草案）

配合 `20261218T1825Z-withdraw-stake-transactions` 架構草案。此為設計估算，未派工、未實作；所有 T 與 PR 編號只在本計劃內使用。範圍、signer 部署與 passphrase 政策待董事長裁決；下表先列建議基線（範圍 A：P0 Earn＋Farms，P1 Liquidity＋KLend；signer 為獨立本地 Signer Host + Unix socket；passphrase 每次由 Signer Host 輸入）。若裁決不同，先以 append-only `amendments.md` 修訂再派工。

## 工程次序與依賴

T1 集中定義共用資料、契約與狀態機骨架並建立所有新 crate 與鎖定依賴（只 T1 改根 `Cargo.toml`／`Cargo.lock`），之後 T2–T5 可並行。T6 的 KVault 插件可在 T1 後開始；T7 組裝完整 CLI Host／terminal 寫入流程（依賴 T1–T6）。T8 Farms 插件＋host 擴充依賴 T1、T2、T4、T7（共用 host 寫入框架）；T9 Liquidity（P1）、T10 KLend（P1）各自插件＋host 擴充依賴 T1、T2、T4、T7；T11（P2）文件、邊界審計與 opt-in 主網模擬 smoke 依賴 T7（可與 P1 並行）。所有預設測試離線、不連網、不用真金鑰；公開介面以 compile_fail 與 allowlist 測試守住。

| 需求 | 實作與驗證任務 | 獨立判定依據 |
|---|---|---|
| R1 | T1、T6、T7、T8、T11 | 唯讀命令零回歸；未支援操作／網路在讀取 signer 前拒絕 |
| R2 | T1、T3、T4、T7、T11 | CLI 相依樹／符號／原始碼無 OpenSSL／金鑰解析；秘密不出現在設定、日誌、輸出、args、env |
| R3 | T1、T6、T7、T8、T9、T10 | preview、確認 digest、越界／過期／取消拒簽；文字與 JSON 同義 |
| R4 | T1、T5、T6、T8、T9、T10 | base-unit 整數＋精確十進位；u64／u128／WAD 邊界；無 f64 |
| R5 | T1、T2、T5、T6、T8、T9、T10 | 交易序列化向量、指令／帳戶／PDA 驗證、大小限制、未知程式拒絕 |
| R6 | T1、T4、T6、T8、T9、T10 | 簽名前模擬；失敗／bounds 越界不簽；scripted RPC fixtures |
| R7 | T1、T3、T4、T7 | signer 只收訊息 bytes、回簽名＋公鑰；本地驗簽；公鑰等於確認錢包；單次簽名 |
| R8 | T1、T4、T7、T8、T9、T10 | 凍結 signed bytes；只重送同 bytes；先查 status；不重簽；unknown／expired 終態 |
| R9 | T1、T5、T8 | refresh／create user state／unstake；cooldown 鏈上時間；虛擬時鐘；不 sleep |
| R10 | T1–T11 | 預設全離線、scripted double、執行時生成測試金鑰；opt-in 僅主網模擬 |
| R11 | T1、T6、T7、T8、T11 | 五層依賴／public surface／表驅動；binding store 與唯讀路徑不變 |
| R12 | T1、T7、T8、T9、T10、T11 | WriteReport 文字／JSON 同義、固定錯誤碼、不洩漏、不 panic |

## T1　共用交易資料、任務宣告、組件狀態機與 crate 骨架

- Requirements: R1–R12
- Contract: yes
- Contract outputs: 本節列出的 data／task-contract 型別與 TaskKind／WriteAuthority；新 crate 可編譯骨架；根 manifest 依賴與 lockfile；公開面 allowlist
- Depends on: none
- Files:
  - 根 `Cargo.toml`、`Cargo.lock`
  - `crates/data/shared/src/**`、`crates/data/shared/tests/**`
  - `crates/components/task-contract/src/**`、`crates/components/task-contract/tests/**`
  - 新 `crates/components/write-transaction/{Cargo.toml,src/**,tests/**}`（`machine!` 狀態機、純操作、public surface）
  - 新 crate 骨架（只有 Cargo.toml、最小 `lib.rs`／mod 宣告與 compile_fail doctest；實作留待各 T）：`crates/plugins/{solana-tx,signer-client,openssl-signer,kvault,farms,kliquidity,tx-submit}/**`
  - 新 `crates/host/signer/{Cargo.toml,src/**}`（套件 `kamino-agent-host-signer`、Signer Host binary `kamino-signer` 骨架；不得被 `host/cli` 依賴）
  - 相關既有 crate 只加 `Cargo.toml` workspace 依賴；不改唯讀行為
- 內容:
  - `data/shared`：`WriteOperation`、`WriteIntent`、`AmountSpec`、`WriteTarget`、`SignerPublicKey`、`SignerSocketPath`、`SignerIdentity`、`TransactionPlan`／`InstructionPlan`／`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`、`SignedTransaction`、`SimulationOutcome`、`QuoteEstimate`、`FeeBound`、`CooldownInfo`、`WriteReport`、`WriteStatus`、`WriteErrorCode`、`ConfirmationDigest`、`Preview`、protocol 請求／回應純資料。欄位私有、具名建構子、驗證拒絕不洩漏原文。
  - `task-contract`：新增交易相關 `TaskKind` 與 `WriteAuthority::{SignExactDigest, ExternalTransactionBroadcast}`（或 T1 等價命名）；保留既有 `HostExclusiveSharedWrite` 只給 binding store 任務；`TaskContract` 宣告只含型別與授權，不加入行為。
  - `components/write-transaction`：以 `machine!` 宣告並實作意圖驗證／確認任務與執行任務（§6.4）；純函數只讀 data；組件不得命名插件或 host；bounded-exhaustive、digest 變異、single-sign、不重簽測試；`public_surface.rs` + compile_fail doctest 驗證內部不外洩。
  - 根 manifest：新增上述 workspace members 與 workspace 依賴；新增依賴限於簽名驗簽／橢圓曲線（必要時）、SHA-256、Base64、必要之 Solana 公鑰／PDA／訊息基本型別；**不把 openssl 加入 `host/cli` 或 `plugins/signer-client` 的相依**；版本由 T1 鎖定並記錄。所有 crate 沿用 workspace version（不改版本號）。
  - `host/signer`：只宣告 `kamino-signer` 執行檔與 Signer Host 的任務表骨架；依賴 data、task-contract、kernel、`plugins/openssl-signer`，不依賴 `host/cli`。
- Done when: 所有新宣告可從 crate 外匯入；既有 crate 編譯與測試全過；`cargo tree -p kamino-agent-host` 不含 `openssl-signer`／`openssl`；狀態機窮舉與 public surface 測試通過；無秘密欄位型別進入 CLI-facing data。
- Verify: `cargo fmt --all -- --check && cargo check --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## T2　Solana 交易編譯／解析插件（`plugins/solana-tx`）

- Requirements: R5、R7、R10
- Contract: no
- Contract inputs: T1 的 `TransactionPlan`、`InstructionPlan`、`AccountMetaPlan`、`UnsignedMessage`、`MessageDigest`
- Contract outputs: none（由 T1 宣告）
- Depends on: T1
- Files: `crates/plugins/solana-tx/**`、`crates/plugins/solana-tx/tests/**`、`fixtures/transactions/**`（只公開交易／公開金鑰向量，絕不含私鑰或 passphrase）
- 內容: 實作 canonical instruction／account meta 序列化、legacy／v0 message 編譯、ALT 解析與解壓縮、1,232-byte 大小檢查、canonical signer 排序與 fee payer 驗證、signature digest 計算、message 反序列化（供 KTX adapter 或 debug 驗證）、簽名組裝與驗簽（verification 可使用純 Ed25519 公鑰介面）；所有轉換拒絕未知版本、重複帳戶衝突、超長 data、超限帳戶、缺 signer、未知程式。純函數在插件內部；對外只有任務狀態機。
- Done when: 固定向量 legacy/v0/ALT 往返一致；1,232 邊界、超限、壞 base64、未知程式、額外 instruction、錯誤 signer 全部拒絕；交易大小與 account meta 驗證可獨立重算；公開面 compile_fail 測試通過。
- Verify: `cargo test --locked -p kamino-agent-plugin-solana-tx`

## T3　Signer 協議與 CLI 端 signer-client 插件（`plugins/signer-client`）

- Requirements: R2、R3、R7、R10
- Contract: no
- Contract inputs: T1 的 signer protocol 資料型別、`UnsignedMessage`、`MessageDigest`、`SignatureBytes`
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/signer-client/**`、`crates/plugins/signer-client/tests/**`、protocol fixtures（只公開請求／回應形狀）
- 內容: 定義並實作 CLI Host 端 Unix domain socket 協議 client：長度前綴／版本協商、frame 大小上限、逾時、`GetIdentity`、`SignMessage`（只送完整未簽 message bytes、digest、network=mainnet-beta、request id）、回應解析、固定錯誤碼映射。**此 crate 不得依賴 openssl、openssl-signer、任何 PEM／金鑰解析、金鑰路徑欄位或 passphrase 型別**。與 fake signer server 測試：正常、未知版本、惡意 frame、逾時、斷線、拒絕、公鑰不符、錯誤簽名長度；斷言送出請求不含檔案路徑、私鑰、passphrase 或環境值。
- Done when: 對 fake server 的協議請求／回應、錯誤與逾時測試齊全；host 不相依 openSSL 的邊界測試可重跑；CLI-facing 型別不含祕密欄位。
- Verify: `cargo test --locked -p kamino-agent-plugin-signer-client`

## T4　OpenSSL 金鑰插件與獨立 Signer Host（`plugins/openssl-signer` + `host/signer`）

- Requirements: R2、R3、R4、R7、R9（金鑰權限／失敗路徑）、R10
- Contract: no
- Contract inputs: T1 的 signer protocol 資料型別、`SignerIdentity`、`SignatureBytes`、`MessageDigest`；`plugins/openssl-signer` 的任務宣告
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/openssl-signer/**`、`crates/plugins/openssl-signer/tests/**`、`crates/host/signer/**`、`crates/host/signer/tests/**`、README/signer 操作說明（最終文件 T11 收斂）
- 內容:
  - `openssl-signer`：只支援 Ed25519 PKCS#8 v1 加密 PEM（拒絕未加密／非 Ed25519／多 block／壞 PEM）；以受信任絕對路徑的 OpenSSL CLI 子程序（無 shell、`env_clear`、版本／version 與 capability probe）或等價 OpenSSL EVP 實作金鑰解密與 `pkeyutl -sign -rawin`；公鑰 SPKI 解析與位址推導；簽名 64 bytes；passphrase 只從 Signer Host 的 TTY／繼承 fd／askpass 取得並以 fd／stdin 管線傳子程序，絕不進 argv、環境、日誌、暫存明文檔；檔案權限 regular/owner/mode 0600／拒 symlink；記憶體 zeroize、`mlock` 盡力、`RLIMIT_CORE=0`；金鑰生成／匯入（若含匯入）不落明文。
  - `host/signer`：獨立 `kamino-signer` 執行檔；只擁有 signer 設定（socket path、金鑰 path、OpenSSL 路徑、解鎖政策）與金鑰；Unix socket 0700 目錄/0600 socket、peer UID 檢查、請求大小／逾時限制、審計（不含秘密）；只接受 `GetIdentity`／`SignMessage`，不執行查詢、不送交易、不連外網；passphrase 取得與快取政策依董事長裁決（預設每次 TTY/fd 不快取；若採快取留介面但實作以裁決為準）；失敗固定錯誤、不洩漏 OpenSSL stderr、子程序逾時終止。
  - 測試：在臨時私有目錄動態產生 Ed25519 加密 PKCS#8 測試金鑰與隨機 passphrase（不提交、不進 fixture）；驗證正確簽名／驗簽、錯 passphrase、未加密 PEM、權限過寬、symlink、目錄缺、OpenSSL 缺失／版本不符（以注入執行檔或環境模擬）、子程序逾時、壞簽名長度、巨大 frame、peer 權限（平台可測者）；每次簽名後無秘密殘留可測（輸出／日誌掃描）；Signer Host 與 CLI 相依隔離測試。
- Done when: 正確路徑簽名驗證成功；所有失敗 fail closed 且零簽名；秘密不輸出；金鑰檔權限與 symlink 測試；Signer Host 可獨立於 CLI 啟動並以 fake client 測試；預設測試不碰真實金鑰／OS keychain。
- Verify: `cargo test --locked -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`

## T5　Solana 交易 RPC／送出插件（`plugins/tx-submit`）

- Requirements: R5、R6、R8、R10
- Contract: no
- Contract inputs: T1 的 `SignedTransaction`、`UnsignedMessage`、`SimulationOutcome`、RPC 回答／錯誤分類
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/tx-submit/**`、`crates/plugins/tx-submit/tests/**`、`fixtures/rpc/**`（公開錄製／合成、不含秘密）
- 內容: 實作注入式 `SolanaRpcTransport` 的任務狀態機，封裝 `getLatestBlockhash`（commitment 明確）、`simulateTransaction`（`sigVerify:false`、`replaceRecentBlockhash:false`）、`sendTransaction`（只收凍結 signed bytes）、`getSignatureStatuses`、`getBlockHeight`／`getFeeForMessage`（如需）；URL/網路 mainnet-only、非 mainnet 零請求；429/5xx/timeout/connection error/JSON-RPC error/duplicate-already processed/未知 status 的分類；不在插件內 sleep、重試或退避（Host 排程在表外）；不保存簽名或金鑰；不解析私鑰。
- Done when: scripted 傳輸覆蓋全部 R6／R8 回應分類、commitment 參數、零請求非 mainnet、錯誤不變空成功、重送僅接受同一 signed bytes；無真網路。
- Verify: `cargo test --locked -p kamino-agent-plugin-tx-submit`

## T6　Earn Vault withdraw 協議插件（`plugins/kvault`）

- Requirements: R3、R4、R5、R6、R9、R10
- Contract: no
- Contract inputs: T1 的 `WriteTarget::EarnVault`、`AmountSpec`、`TransactionPlan`、帳戶／slot 資料
- Contract outputs: none
- Depends on: T1
- Files: `crates/plugins/kvault/**`、`crates/plugins/kvault/tests/**`、`fixtures/kvault/**`（公開／合成帳戶資料）
- 內容: 讀取並驗證 KVault program owner、VaultState layout、shares mint、user shares ATA、vault farm（若有；delegated farm 份額需先 unstake）、active reserves、token mint／decimals、token program；計算 shares→underlying quote（精確定點／整數，含 slot 時點與 bounds，不確定不補零）；建立 canonical `TransactionPlan`（create ATA／user state 如需、refresh、farm unstake（如需）、KVault withdraw／withdrawFromAvailable／reserve disinvest 帳戶與 `sharesAmount` u64、compute budget）；拒絕未知 vault、錯 mint、份額不足、非全份額的 `all` 邏輯與超限金額。KTX `/ktx/kvault/withdraw` 只可作為可選 adapter，且必須經 T2 解碼驗證對照 canonical plan；`amount` 語意未證前不得使用 KTX 直接簽。所有協議細節留在插件，不外洩 host／元件。
- Done when: 固定帳戶資料＋手算向量產生可核對 plan（全數、部分、有／無 vault farm、缺 ATA、缺帳戶、錯 owner／mint、壞 layout、quote 成功／不可得）；無 f64；無 KTX opaque 交易；測試無網路。
- Verify: `cargo test --locked -p kamino-agent-plugin-kvault`

## T7　CLI Host 與 terminal 的 Earn withdraw 寫入流程

- Requirements: R1–R8、R10–R12
- Contract: no
- Contract inputs: T1 的寫入資料／狀態機；T2–T6 任務宣告與實作
- Contract outputs: none
- Depends on: T1、T2、T3、T4、T5、T6
- Files: `crates/plugins/terminal/{src/**,tests/**}`、`crates/host/cli/{src/**,tests/**}`、README 使用說明（T11 收斂）
- 內容:
  - terminal：新增 preview 文字／JSON 投影、write report 文字／JSON 投影、確認輸入任務（TTY 明確確認；非 TTY／`--json` 使用兩階段 `--confirm-digest`；拒絕空白／錯誤 digest；prompt 與 stdout 分流）；關閉既有輸出測試回歸。
  - host/cli：新增 `withdraw` 命令（Earn vault；target／shares／all、`--wallet` 或唯讀 binding、signer socket 設定、`--confirm-digest`）；唯讀命令路由／配置完全不變且不碰 signer／tx-submit；表驅動串接 T1 組件與 T6／T2／T5／signer-client；Host 表外管理 RPC 逾時、status 輪詢、同 bytes 重送退避、嘗試上限與虛擬時鐘注入；signer socket 連線失敗、公鑰不符、確認過期、模擬失敗、送出不明等全部終態；報告不洩漏秘密；寫入流程不修改 binding store。
  - 測試：host wiring 以 scripted 任務斷言順序、值傳遞、單次簽名、不重簽、唯讀命令不初始化寫入任務；acceptance 用 fake signer server + scripted RPC／時間／config 做完整離線成功與失敗；CLI 不讀金鑰掃描（cargo tree／binary symbol／source scan／fake request）；無真網路、真金鑰。
- Done when: Earn withdraw 全流程離線 acceptance 成功與每個失敗終態可重現；唯讀命令輸出／測試零變化；CLI 不讀金鑰邊界測試通過；文字與 JSON 同義；退出碼固定。
- Verify: `cargo test --locked -p kamino-agent-plugin-terminal -p kamino-agent-host`

## T8　Farms stake／unstake／withdraw-unstaked 插件與 host 整合

- Requirements: R1、R3–R10、R12
- Contract: no
- Contract inputs: T1 的 `WriteTarget::Farm`、`AmountSpec`、plan／報告資料；T7 host 寫入框架
- Contract outputs: none
- Depends on: T1、T2、T4、T7
- Files: `crates/plugins/farms/**`、`crates/plugins/farms/tests/**`、`fixtures/farms/**`、`crates/plugins/terminal/**`（如新增命令文字分型）、`crates/host/cli/{src/**,tests/**}`
- 內容: 新增 `stake`、`unstake`、`withdraw-unstaked` 命令；只支援非 delegated farm（驗證 FarmState owner、token.mint／decimals、無 delegated farm 條件、stake token mint）；建立 canonical plan：`createNewUser`（若 UserState PDA 不存在，展示 rent）、`refreshFarm`（scope prices accounts）、`refreshUser`（如已有 state）、`stake`（base-unit u64）、`unstake`（WAD-scaled u128、clamp／溢位檢查）、`withdrawUnstakedDeposits`（檢查 pending cooldown 時間，未到拒絕）；cooldown 時間取自鏈上狀態，使用 Host 注入時鐘僅作顯示／等待排程，不以 sleep 作正確性預言；farm 的 lockup／不可逆風險進 preview；同一確認不可重複 stake。
- Done when: 固定 farm／user state 帳戶資料與手算向量覆蓋新／舊 UserState、stake 成功、額度不足、delegated farm 拒絕、unstake WAD 邊界、cooldown 前後、缺 scope prices、refresh／create 前置交易、RPC 失敗；host 離線 acceptance 全通過。
- Verify: `cargo test --locked -p kamino-agent-plugin-farms -p kamino-agent-host`

## T9　Liquidity strategy withdraw-all 插件與 host 整合（P1）

- Requirements: R3–R8、R10–R12
- Contract: no
- Contract inputs: T1 的 `WriteTarget::LiquidityStrategy`、`AmountSpec::SharesAll`、plan；T7 host 寫入框架
- Contract outputs: none
- Depends on: T1、T2、T4、T7
- Files: `crates/plugins/kliquidity/**`、`crates/plugins/kliquidity/tests/**`、`fixtures/kliquidity/**`、`crates/host/cli/{src/**,tests/**}`
- 內容: 新增 `withdraw` 的 Liquidity all-shares 目標（`--strategy`）；讀 strategy／pool／position／tick arrays／vaults／user token accounts；建立 canonical plan：compute budget、缺 ATA 建立、prerequisite、withdraw all shares、可選 close shares ATA；LUT 用 `/luts/find-minimal`（主機 transport 讀取）並排除策略自帶 stale LUT；部分份額與未知 strategy／非 live 策略／pool 不一致拒絕；風險（無 KTX、多帳戶、compute limit、LUT 缺失、DEX 程式）在 preview 呈現。
- Done when: 固定 strategy 帳戶樣本與故障注入覆蓋 plan 全部指令／帳戶、LUT 解析／缺失、ATA 建立、close、超限、部分份額拒絕、模擬失敗不簽名；host 離線 acceptance；仍不由 CLI 直簽未解析交易。
- Verify: `cargo test --locked -p kamino-agent-plugin-kliquidity -p kamino-agent-host`

## T10　KLend reserve 即時 withdraw 插件擴充與 host 整合（P1）

- Requirements: R3–R8、R10–R12
- Contract: no
- Contract inputs: T1 的 `WriteTarget::KlendReserve`、`AmountSpec::BaseUnits`、plan；既有 `plugins/klend` 讀取能力與 layout；T7 host 寫入框架
- Contract outputs: none
- Depends on: T1、T2、T4、T7
- Files: `crates/plugins/klend/{src/**,tests/**}`、`fixtures/klend/**`、`crates/host/cli/{src/**,tests/**}`
- 內容: 在既有 `klend` 插件新增 reserve withdraw 的交易計劃任務（重用既有解碼／layout，不新增重複 layout）；驗證 market／reserve 關聯、liquidity mint／decimals、錢包 cToken ATA／destination ATA、reserve 即時流動性；建立 `redeemReserveCollateral` 或等價本地 canonical plan；只支援即時可用流動性，遇到 queue-enabled／不足／obligation collateral 情境固定拒絕，不自動 enqueue／cancel／withdraw queued；KTX klend withdraw 只可作解碼驗證後的 adapter，語意未證不用；風險（無 obligation、無 queue、swap 不存在）列 preview。
- Done when: 固定 market／reserve 帳戶資料＋手算向量覆蓋成功、缺 ATA、cToken 不足、reserve 錯 market、mint 錯、流動性不足／queue 情境拒絕、模擬失敗、RPC 失敗；host 離線 acceptance；不改既有唯讀 KLend 查詢行為。
- Verify: `cargo test --locked -p kamino-agent-plugin-klend -p kamino-agent-host`

## T11　Signer 邊界審計、文件與 opt-in 主網模擬 smoke（P2）

- Requirements: R1、R2、R10、R11、R12
- Contract: no
- Contract inputs: 全部 P0（及已合併 P1）實作
- Contract outputs: none
- Depends on: T7（P1 合併後可追加覆蓋）
- Files: `README.md`、`docs/signing/**`（新增操作指南：金鑰生成、OpenSSL 格式、signer 啟動、權限、passphrase 政策、零化與限制；不得含真實金鑰）、`crates/host/cli/tests/mainnet_smoke.rs`（並存既有唯讀 smoke；新增主網 **模擬** write smoke 或同檔分開測試）、邊界審計測試腳本／測試（相依樹、符號、原始碼、秘密掃描）。
- 內容: README 補寫入命令、preview／確認流程、signer socket、OpenSSL 金鑰庫、安全限制與主網風險；新增 opt-in `#[ignore]` 主網模擬 smoke（`KAMINO_RUN_MAINNET_SMOKE=1`；只建立未簽交易並 simulate，不讀金鑰、不簽名、不送出；公開錢包／只讀；可選 skill/wallet 參數）；撰寫並跑通 `cargo tree`／binary strings／source scan 測試斷言 CLI 不相依 openssl／金鑰解析器、公開面無秘密欄位；可選 OS 層行程隔離測試文件（strace／fs_usage／獨立 OS 使用者）；實作／記錄硬體錢包 provider 的協議預留位置（只文件與 enum 預留，不實作 provider）；確認 `cargo test` 預設離線、CI 不跑網路。
- Done when: 文件與實作一致；邊界測試全通過；主網 smoke 只作為手動 opt-in 模擬並清楚說明不可簽名；任何真實主網寫入不在測試或 CI 中。
- Verify: `cargo test --locked --workspace --all-targets`；另手動執行文件化的 opt-in 模擬命令（網絡可用時），結果只記錄為觀察，不作發布門檻。

## 驗證深度

- **狀態機**：以 `machine!` 宣告並以表格窮舉 `write-transaction` 授權／執行全部可達狀態與缺格；合併行為等價狀態時保留失敗事件序列；關鍵不變量（單次簽名、不可重簽、確認 digest 綁定、越界回退、未知終態）以 bounded-exhaustive 與變異注入（改 digest、改金額、改 signer、加未知 instruction、重放舊回覆、重複送事件）驗證測試會失敗。
- **交易與協議**：固定帳戶資料＋手算向量核對 program id、instruction data discriminator、account metas、PDA、ATA、WAD／base-unit 轉換、quote；legacy／v0／ALT 序列化與 1,232-byte 邊界向量；不以主網或真實金鑰作預言。
- **金鑰與 signer**：OpenSSL 金鑰只在測試進行時以臨時目錄＋隨機 passphrase 生成，測試後刪除；測試掃描確認 repo 無任何私鑰／passphrase／keypair 檔（`.json` 或 PEM）；fake signer + 真實 Signer Host 隔離測試；CLI 相依樹、binary symbol、source scan、協議請求內容檢查；支援平台可加系統呼叫追蹤，無工具時以獨立 OS 使用者／權限隔離驗證。
- **時間與網路**：所有 RPC、模擬、狀態、signer、時間皆以 scripted double／fake／虛擬時鐘取代；不 sleep、不用真實逾時作正確性預言；主網只允許手動 opt-in 模擬，無真金私鑰、無 OS keychain。
- **閘門**：每個 PR 必跑自己的對應 Verify 與 workspace 閘門（fmt、check --locked、clippy -D warnings、test --workspace --locked）；contract／fixture 變更必須附實際錄製或合成證據與拒絕樣本；不合併測試為綠但做法違反上述規則的 PR。

## PR 拆分、依賴與驗收

| PR | 任務 | 優先 | 範圍與 crate | 依賴（base） | 獨立驗收（PR 必跑） | 風險／注意 |
|---|---|---|---|---|---|---|
| PR1 | T1 | P0 | 共用資料＋task-contract＋`components/write-transaction` 狀態機＋所有新 crate 骨架＋根 manifest/lock | main | workspace 閘門；狀態機窮舉、public surface、compile_fail；cargo tree CLI 不含 openssl／openssl-signer | contract 先行；只此 PR 改根 manifest |
| PR2 | T2 | P0 | `plugins/solana-tx` 編譯／解析／驗證／大小／digest | PR1 | `cargo test -p kamino-agent-plugin-solana-tx`；交易向量、ALT、1,232 邊界 | 不引入重型 Solana client；不存私鑰向量 |
| PR3 | T3 | P0 | `plugins/signer-client` Unix socket 協議 client（不含 OpenSSL） | PR1 | `cargo test -p kamino-agent-plugin-signer-client`；fake server、惡意 frame、請求無秘密 | 與 PR4 並行，協議型別在 PR1 |
| PR4 | T4 | P0 | `plugins/openssl-signer` OpenSSL 金鑰格式／簽名＋`host/signer` 獨立 `kamino-signer` 程序 | PR1 | `cargo test -p kamino-agent-plugin-openssl-signer -p kamino-agent-host-signer`；動態測試金鑰、權限、錯 passphrase、版本／子程序失敗 | 不在 CLI 相依樹；不提交密鑰；passphrase 政策待裁決 |
| PR5 | T5 | P0 | `plugins/tx-submit` RPC blockhash／simulate／send／status | PR1 | `cargo test -p kamino-agent-plugin-tx-submit`；scripted 回應與失敗分類、只送凍結 bytes | 不在插件內重試／sleep；Host 排程另測 |
| PR6 | T6 | P0 | `plugins/kvault` Earn withdraw 目標／quote／canonical plan（含 delegated farm unstake） | PR1（可與 PR2–5 並行） | `cargo test -p kamino-agent-plugin-kvault`；手算向量、錯 owner／mint、缺帳戶、KTX opaque 拒絕 | KTX amount 語意未證；本地 builder 為準 |
| PR7 | T7 | P0 | terminal preview／確認／report＋CLI host `withdraw` 完整離線流程 | PR1–PR6 | `cargo test -p kamino-agent-plugin-terminal -p kamino-agent-host`；全流程 acceptance、唯讀零回歸、CLI 不讀金鑰掃描 | 先令寫入框架可擴充，供 PR8–9 使用 |
| PR8 | T8 | P0 | `plugins/farms` stake／unstake／withdraw-unstaked＋host 整合 | PR1、PR2、PR4、PR7 | `cargo test -p kamino-agent-plugin-farms -p kamino-agent-host`；delegated 拒絕、WAD、cooldown、user state | 只非 delegated farm；不能 sleep 等 cooldown |
| PR9 | T9 | P1 | `plugins/kliquidity` withdraw-all＋host 整合 | PR1、PR2、PR4、PR7 | `cargo test -p kamino-agent-plugin-kliquidity -p kamino-agent-host`；多帳戶 plan、LUT、compute、全份額 | 只 all shares；DEX 帳戶／LUT 複雜，無 KTX |
| PR10 | T10 | P1 | `plugins/klend` reserve 即時 withdraw＋host 整合 | PR1、PR2、PR4、PR7 | `cargo test -p kamino-agent-plugin-klend -p kamino-agent-host`；market／reserve 驗證、queue／obligation 拒絕 | 不含 queue／obligation；KTX 未證不用 |
| PR11 | T11 | P2 | 文件、signer 邊界審計、opt-in 主網模擬 smoke、hardware provider 預留 | PR7（及 P1 合併後） | workspace 閘門；邊界掃描；手動 opt-in 模擬命令 | 不實作真主網寫入測試；無密鑰入庫 |

**執行順序**：PR1 先合併；PR2、PR3、PR4、PR5、PR6 可在 PR1 後並行；PR7 等 PR1–PR6 合併後整合並驗收完整寫入流程；PR8 在 PR7 後接續（P0 完成）；PR9、PR10 可並行（P1）；PR11 在 P0 後（P1 合併後補文件覆蓋）。任何 PR 不得順帶改版本號或修改已批准計劃條款；修訂先寫 `amendments.md`。
