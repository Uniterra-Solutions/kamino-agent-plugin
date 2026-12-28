# uniclaviger 跨鏈橋能力｜任務切分（2026-12-28）

由軟件開發司司長切分，主任核對後寫入。基線 main `e0d17e7`；需求 `requirements.md`（R1–R20、D1–D9，含 D4a／D4b）與架構 `architecture.md` 已定案。本表只切分；`plans/` 對實作者唯讀。

共用規則（每項 T 都適用）：
- 每項 T 一位 worker、一個獨立 PR；`Files` 是唯一可寫範圍，不存在檔案視為新增。不同 T 檔案不重疊；跨組只在 foundation 合併後由實作 T 接手對應 crate 的 `lib.rs`（每 crate 只有一個實作 owner）。
- 不新增 universal contract layer 或通用測試框架；沿用既有 `data!`/`machine!`、`components/task-contract` 宣告、既有 store lock/CAS 與 fail-closed 錯誤形狀、既有離線替身與業務測試 oracle（`crates/host/cli/tests/position_support/*` 只作參考，不修改、不共用其檔）。
- 舊有 read/bind/四個 position 命令、`tx-output/v2`、`position-previews/v2`、v1 signer 行為與舊測試向量不得放寬（R20）；所有新契約拒絕非法輸入且失敗關閉。
- 已確認架構邊界：signer 保留 v1 Ed25519/Solana-only，新增 v2 envelope（scheme／chain／slot／expected identity／digest／capability），舊單 key 啟動等價單一 Solana slot；solana-tx 不改，CCTP 編碼與本地 Ed25519 驗簽全在 solana-cctp，經 chain-neutral frozen signed bytes 交既有 tx-submit；EVM／Iris endpoint 只用 network-specific flag → env → public default（`--ethereum-rpc-url`／`UNICLAVIGER_ETHEREUM_RPC_URL`、`--arbitrum-rpc-url`／`UNICLAVIGER_ARBITRUM_RPC_URL`、`--iris-url`／`UNICLAVIGER_IRIS_URL`），不用 config file endpoint keys、不以 Solana RPC 設定 fallback；store 分 `BridgeRecordTask`（`bridge-transfers/v1`）與 `BridgePreviewTask`（`bridge-previews/v1`）兩個獨立 HostExclusive authority；橋接輸出用獨立 `bridge-output/v1`（不動 `tx-output/v2`）。
- 不納入 P1 或明確排除項：不建立 ATA、不回收租金、不清授權（R11 只顯示殘留授權與處置指引）、不做歷史多筆 UI、限時通知、批次／拆單／swap／任意合約呼叫／代付／退款承諾；D9 不新增 devnet／testnet 分支，驗收用離線替身 RPC／Iris、測試 signer、固定 fixtures、clock 與故障注入。

## Group: foundation（前置契約，Contract: yes）

### F01 跨鏈資料模型契約（R1, R3–R6, R8–R16, R18, R19）
- Group: foundation
- Contract: yes
- Contract outputs: `uniclaviger_data::bridge` 的凍結純資料：route（EthereumMainnet、ArbitrumOne、SolanaMainnetBeta 與僅四條雙向原生 USDC 路線）、chain-domain、checked native USDC amount（6 位小數、>0、≤10,000,000 USDC、不截斷）、Standard/Fast 模式與 fee bound、付款人／收款人／Solana ATA 身分、CCTP burn message（domain、asset、amount、recipient、message id）、Iris attestation 狀態、逐步 simulation receipt（bind message digest/slot/result/必要 diff）、transfer record（source request identity、burn tx identity、message identity、已核對 domain/amount/recipient、每步狀態、last-known facts）、狀態與下一步 enum（含 submit unknown、attestation pending/expired/ready、manual intervention）、EVM/Solana transaction identity、chain-neutral frozen signed bytes envelope（及必要時 additive raw-transaction variant，不動舊型別）、錯誤碼＋stage＋retryable＋nextAction、R18 單一輸出報告（金額精確十進位字串、缺值 null 加原因、submitted true/false/unknown、全程狀態、兩端 tx identity、下一步）。bridge 專用 TTL 常數與 preview schema 版本常數（不重用 position 常數）。
- Contract inputs: 既有 `shapes::*`（AccountId、RequestId、ExactDecimal、Network、Timestamp、SafeError）、`kernel::data!`；不依賴任何 plugin 或 I/O。
- Depends on: none
- Files: `crates/data/shared/src/bridge.rs`, `crates/data/shared/src/lib.rs`（只加 `pub mod bridge;`）, `crates/data/shared/tests/bridge_data.rs`
- R#: R1, R3, R4, R5, R6, R8, R9, R12–R16, R18, R19
- Done when: 所有跨邊界值有 checked constructor 且反序列化走同一檢查；零、負數、超精度、>10M、零地址、錯鏈、錯 mint/owner、缺欄位均拒絕；「未知」必帶原因，不以可選欄位代替；serde round-trip 與 compile_fail/邊界測試確立，無 I/O、clock、RPC、ABI、風險判斷或判斷方法；舊 position/write/signer 資料與測試不變。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test bridge_data --test data --test oracle_data --test position_data --test write_data`

### F02 Signer protocol data：EVM ECDSA 與獨立 slot（R9, R10, R20）
- Group: foundation
- Contract: yes
- Contract outputs: `uniclaviger_data::signer` versioned protocol envelope：保留 v1 Ed25519/Solana-only wire contract；新增 v2 純資料 `SignatureScheme` 加 `EvmEcdsa`（secp256k1）、chain identity（Ethereum Mainnet、Arbitrum One、Solana mainnet-beta，不用 Solana 專用 `Network` 硬塞 EVM 鏈）、key-slot identity（Solana Ed25519 slot、EVM ECDSA slot 互斥）、capability、每 slot public identity／unlock state、`SignMessage`/`SignerRequest` 綁定 scheme、chain、slot、expected public identity、digest、capability；EVM 簽章（r||s||v 65 bytes）與 EVM 公鑰／地址形狀；舊 v1 `GetIdentity`/`SignMessage` 形狀與常數保留。
- Contract inputs: 既有 `signer.rs`、`shapes::{RequestId, Network}`、`write::{MessageDigest, WriteErrorCode, SignerSocketPath}`；不重用固定 32/64 bytes 的 `SignerPublicKey`/`SignatureBytes` 表達 EVM 身分與簽章。
- Depends on: none
- Files: `crates/data/shared/src/signer.rs`, `crates/data/shared/tests/signer_protocol_data.rs`, `fixtures/transactions/signer-protocol-v2.json`
- R#: R9, R10, R20
- Done when: 建構／反序列化即拒絕 scheme／chain／slot／expected identity 任一不符；身分資料無私鑰、key path、passphrase；v1 向量與舊 constructor 不變；v2 client 對 v1-only signer 得明確 protocol-version／unsupported-capability，v2 signer 只在 Solana-only 條件接受 v1 request；舊單 key 啟動等價單一 Solana slot，不接受 EVM request；CLI-facing crate 仍無 control protocol 形狀（compile_fail 保留）；protocol 版本常數與 v2 固定向量一致。
- Verify: `cargo test --locked --offline -p uniclaviger-data --test signer_protocol_data --test data --test write_data --test position_data`

### F03 task-contract 跨鏈抽象 task 與 write authority 宣告（R8, R9, R12–R16, R19）
- Group: foundation
- Contract: yes
- Contract outputs: `components/task-contract` 新增 task 宣告（TaskKind、TaskContract、WriteAuthority）：bridge precheck/quote、approve、burn、attest/status、resume、receive、bridge signer capability、bridge submit；新增兩個獨立 host-exclusive authority：`HostExclusiveBridgeRecordWrite`（BridgeRecordTask）與 `HostExclusiveBridgePreviewWrite`（BridgePreviewTask），與既有 `StoreBindingTask`、`PreviewStoreTask`、`SignMessageTask`、`SubmitTransactionTask` 分離；輸入／answer／result classification 只用抽象資料與 capability，不含 chain 名稱、CCTP/EVM/Solana plugin 名稱。
- Contract inputs: F01 bridge 資料型別、F02 signer 資料型別、既有 `WriteAuthority`/`TaskContract` 宣告。
- Depends on: F01, F02
- Files: `crates/components/task-contract/src/contracts.rs`, `crates/components/task-contract/tests/bridge_contracts.rs`
- R#: R8, R9, R12–R16, R19
- Done when: crate 仍為 branchless 宣告層；`StoreBindingTask` 仍是唯一 `HostExclusiveSharedWrite`、`PreviewStoreTask` 仍是唯一 position preview write；BridgeRecordTask 與 BridgePreviewTask 各自是唯一對應 bridge authority；既有 authority 宣告與舊測試不變；無 plugin/chain 名詞、無判斷 helper。
- Verify: `cargo test --locked --offline -p uniclaviger-component-task-contract`

### F04 橋接 CLI 語法、endpoint/config 鍵與 R18 輸出契約（R2, R6–R9, R18）
- Group: foundation
- Contract: yes
- Contract outputs: bridge argv 語法（routes/quote/prepare/approve/burn/status/resume/reattest/receive；預設等同 `--simulate-only`；只接受 `--execute --confirm-digest <64 hex>`）、refusal matrix 與 help 文字；明確 endpoint 鍵契約（Ethereum `--ethereum-rpc-url` → `UNICLAVIGER_ETHEREUM_RPC_URL` → Ethereum public default；Arbitrum `--arbitrum-rpc-url` → `UNICLAVIGER_ARBITRUM_RPC_URL` → Arbitrum public default；Iris `--iris-url` → `UNICLAVIGER_IRIS_URL` → Iris public default；每層取第一個非空值，首個非空無效即拒絕、不落到下一層或另一網路；不用 config file endpoint keys、不用通用 rpc-url alias、不以 Solana 設定 fallback）；公共 RPC 揭露（模擬前明示 public RPC 可見地址與交易意圖）；`bridge-output/v1` 獨立 schema（不修改 `tx-output/v2`）與 text/JSON 由同一 sealed report 投影：一次一份、精確十進位字串、null 加原因、submitted true/false/unknown、當步結果 vs 全程狀態、兩端 tx identity、下一步、退出碼 0/1/2（有效查詢含部分結果 0、當步成功模擬/確認 0、業務失敗或提交未知 1、語法錯誤只 stderr 2）；輸出敏感資料掃描（禁私鑰、助記詞、完整 signed tx、socket path、RPC credential）。
- Contract inputs: F01 bridge 報告資料型別；既有 terminal `input`/`position_input`/`position_output` 慣例（不修改）。
- Depends on: F01
- Files: `crates/plugins/terminal/src/bridge_input.rs`, `crates/plugins/terminal/src/bridge_output.rs`, `crates/plugins/terminal/src/lib.rs`（只加模組與 exports）, `crates/plugins/terminal/tests/bridge_cli.rs`, `contracts/bridge/bridge-output-v1.schema.json`, `fixtures/transactions/bridge-output.json`
- R#: R2, R6, R7, R8, R9, R18
- Done when: 語法／拒絕矩陣覆蓋所有命令、網路組合（拒未批路線、EVM↔EVM、同鏈）、缺執行意圖、錯／缺 digest、`--yes`／stdin／env 授權、重複選項；schema 與固定 golden fixture 與 text/JSON 投影一致；既有 position 輸入輸出、`tx-output/v2` schema、`ParsedPositionCommand` 不變；terminal 不作業務判斷、不解析交易。
- Verify: `cargo test --locked --offline -p uniclaviger-terminal`

### F05 跨鏈 profile／CCTP 凍結 fixture 與契約向量（R1, R2, R4, R14）
- Group: foundation
- Contract: yes
- Contract outputs: `fixtures/bridge/` 只讀向量集：Ethereum Mainnet（chain id 1、domain 0）、Arbitrum One（42161、domain 3）、Solana mainnet-beta（domain 5）三個獨立 profile（原生 USDC、TokenMessengerV2、MessageTransmitterV2、Solana CCTP program、USDC mint 與 ATA 樣本）；CCTP 標準／Fast 報價與費用上限樣本；Iris attestation 樣本（pending、ready、expired、fast 逾期、限流）；合法與惡意 burn message／proof 樣本（錯 domain、錯 asset、錯 recipient、金額不符、他筆有效證明替換、已消耗、缺入帳證據）；transfer record 狀態／續辦／多候選樣本；全部標 `real` 或 `synthetic` 並記錄來源雜湊。
- Contract inputs: 需求 R1–R20、架構 route/profile 定義；純資料與檔案，無程式依賴。
- Depends on: none
- Files: `fixtures/bridge/**`, `scripts/validate_bridge_fixtures.py`
- R#: R1, R2, R4, R14
- Done when: 兩個 EVM profile 完全分開且不可互換；所有向量明示 real/synthetic，無 secrets；script 驗 JSON 結構、必要欄位、雜湊、profile 不串線與負向量存在；fixture 之後不得被實作 T 修改。
- Verify: `python3 scripts/validate_bridge_fixtures.py`

### F06 新 crate 骨架與 workspace 註冊（R1, R10, R18, R20）
- Group: foundation
- Contract: yes
- Contract outputs: 四個新 crate 的空骨架與 workspace 註冊：`uniclaviger-component-bridge-transfer`、`uniclaviger-cctp`、`uniclaviger-evm`、`uniclaviger-solana-cctp`；根 `[workspace.dependencies]` 新增四個 path 條目與實作所需外部依賴（含 Keccak-256 用 `sha3`、`ureq`、`base64`、`bs58`、`solana-message`、`solana-pubkey`、`ed25519-dalek`、`sha2`、`serde`、`serde_json`、`openssl` 等按 crate 分配）；各新 crate 的 `Cargo.toml` 與最小 `src/lib.rs` stub；更新 `Cargo.lock`。之後實作 T 不需再動任何 Cargo.toml／Cargo.lock（I09 需在 host/cli 加 workspace 依賴，是唯一例外）。
- Contract inputs: 既有 workspace 五層 glob members 與 lockfile。
- Depends on: none
- Files: `Cargo.toml`, `Cargo.lock`, `crates/components/bridge-transfer/{Cargo.toml,src/lib.rs}`, `crates/plugins/cctp/{Cargo.toml,src/lib.rs}`, `crates/plugins/evm/{Cargo.toml,src/lib.rs}`, `crates/plugins/solana-cctp/{Cargo.toml,src/lib.rs}`
- R#: R1, R10, R18, R20
- Done when: `cargo check --locked --offline --workspace --all-targets` 綠；新 crate 分層依賴只向內（component 只依 kernel/data/task-contract；plugins 不互依）；無 OpenSSL 進入 CLI 側 crate；離線 cache 已含 `sha3`；既有 crate 無檔案變更。
- Verify: `cargo check --locked --offline --workspace --all-targets`

**foundation 並行度**：DAG 為 F01、F02、F05、F06 四項可同時開工；F04 於 F01 後、F03 於 F01+F02 後開始。最大並行度 4。

## Group: implementation（引用凍結契約；Contract: no）

### I01 bridge-transfer component 狀態機與 step digest／policy（R1, R3–R9, R12–R16, R18, R19）
- Group: implementation
- Contract: no
- Contract outputs: `bridge-transfer` 公開 task 狀態機與 session：route/amount precheck、quote、approve needed/skipped、burn simulation/confirmed/unknown、attestation pending/expired/ready、receive simulation/confirmed/unknown、completed、manual intervention；每寫步獨立 digest（綁 route、chain、account、recipient、amount、mode、fee bound、message identity、signer slot+scheme）與 300 秒 TTL／單次 claim／核身／重模擬；status/resume 只還原已完成步驟、絕不產生新 burn；多候選須選定不猜測；submit unknown 禁自動再 burn；只以 plugin typed answer 查表推進，無 plugin 名稱、無 I/O／clock／retry／Iris 等候在狀態機內。
- Contract inputs: F01 bridge 資料、F03 task 宣告（only kernel/data/task-contract）。
- Depends on: F01, F03
- Files: `crates/components/bridge-transfer/src/{lib.rs,task.rs,digest.rs,status.rs,policy.rs}`, `crates/components/bridge-transfer/tests/bridge_machine.rs`（`Cargo.toml` 與 stub `src/lib.rs` 由 F06 落地後接手）
- R#: R1, R3–R9, R12–R16, R18, R19
- Done when: 每個 machine cell 與可達路徑有界窮舉測試；無 simulation→sign/send 邊、無 sign 後回簽邊、無「狀態機內睡／重試」；費用上限等值與超一元、299999/300000ms、時鐘倒退、跨步重用 digest 均拒；任一欄位變更令舊確認失效；狀態／下一步／進度可由機器直接區分；R8 fail-closed 無可用 digest 即禁執行。
- Verify: `cargo test --locked --offline -p uniclaviger-component-bridge-transfer`

### I02 cctp plugin：協議常數、message binding、Iris 與報價（R1–R3, R5–R7, R13–R15）
- Group: implementation
- Contract: no
- Contract outputs: CCTP V2 protocol constants、route/domain allowlist、原生 USDC 與 burn amount／fee bounds、burn message 解碼與綁定核對（domain、asset、recipient、amount、message id，拒錯置／替換證明）、Iris 公開 attestation 查詢與狀態分類（pending、ready、expired、fast 逾期、限流；注入 HTTP transport）、Standard/Fast 報價及模式結果（轉出額、預估協議費、最高可扣 USDC、最低實收、Fast 額度不足即停並提供重報價選項、提交後協議按 Standard 處理時並列請求與實際模式、不重燒不擅加費）；不建交易、不簽名、不廣播、不決定 CLI 確認、不依賴其他 plugin。
- Contract inputs: F01 bridge 資料、F05 fixtures（CCTP/Iris 樣本）、F03 宣告。
- Depends on: F01, F05
- Files: `crates/plugins/cctp/src/{lib.rs,task.rs,constants.rs,quote.rs,message.rs,iris.rs}`, `crates/plugins/cctp/tests/{cctp_quote,cctp_message,iris_attestation,public_surface}.rs`
- R#: R1, R2, R3, R5, R6, R7, R13, R14
- Done when: 每個報價欄位與未知費用區分明確、未知不填零；負向量（錯 domain／asset／recipient／金額、他筆證明、過期、限流）全部 fail-closed 且保留進度分類；無 network/clock 直接呼叫（time 由 Host 注入）；public surface 只露 task 與宣告型別；無交易建構／簽名／私鑰。
- Verify: `cargo test --locked --offline -p uniclaviger-cctp`

### I03 evm plugin：兩個 immutable profiles、EVM RPC、allowance、交易編碼與 event（R1, R2, R4, R5, R11–R14）
- Group: implementation
- Contract: no
- Contract outputs: Ethereum Mainnet 與 Arbitrum One 兩個不可互換 immutable profile（chain id、USDC、TokenMessengerV2、MessageTransmitterV2、spender allowlist、各自 public default RPC 與 chain-id 核對）；profile endpoint 政策（network-specific flag → env → public default，首個非空無效即拒、不暗換、不讀 Solana 設定、不用 config file endpoint keys）；原生 USDC 識別（拒 USDC.e／同名假幣）；allowance 讀取與指定 spender 本次所需額度 approve（不授無限額、足額略過、R11 只回報殘留授權與風險指引）；nonce、gas、fee bound、calldata（固定 ABI 選擇子）、receipt/event 抽取（burn message、receive 事件）、EVM transaction 編碼（含 Keccak-256 hash）；注入 JSON-RPC transport；不讀 Solana 設定、不支援任意合約呼叫／EVM↔EVM／其他資產、不持有私鑰、不自動 revoke。
- Contract inputs: F01 bridge 資料、F05 兩網路 profiles fixtures、F03 宣告。
- Depends on: F01, F05
- Files: `crates/plugins/evm/src/{lib.rs,task.rs,profile.rs,endpoint.rs,usdc.rs,allowance.rs,nonce_gas.rs,calldata.rs,receipt.rs,event.rs,encode.rs}`, `crates/plugins/evm/tests/{evm_profile,evm_endpoint,evm_allowance,evm_codec,evm_receipt,public_surface}.rs`
- R#: R1, R2, R4, R5, R11, R12, R13, R14
- Done when: 兩 profile 竄線（互換 chain id／contract address／endpoint）全部拒絕；錯 RPC 網路、限流保留受影響網路與進度；USDC.e／假 USDC 簽名前拒；approve 僅本次額度且回報殘留授權與風險；交易解碼可由獨立向量反查；無無限 allowance、無任意呼叫、無私鑰。
- Verify: `cargo test --locked --offline -p uniclaviger-evm`

### I04 solana-cctp plugin：program layout、ATA 檢查、message 抽取與 Solana 交易編碼（R1, R2, R4, R5, R12–R14）
- Group: implementation
- Contract: no
- Contract outputs: Solana CCTP V2 program/account layout、原生 USDC mint、USDC ATA 存在與 owner/mint 檢查（不存在即在 burn 前停止，不代建）、event account 與 message 抽取、burn／receive instruction planning、fee/rent 檢查、Solana transaction（message）編碼、本地 Ed25519 對 frozen bytes 的驗簽、交付 chain-neutral frozen signed bytes envelope 給既有 tx-submit public task 與 rpc transport；不改 solana-tx KLend enum／allowlist／compile／公開 task；不建立 ATA、不代付目的鏈、不接受其他 mint、不簽名／廣播、不帶入 Kamino assumptions。
- Contract inputs: F01 bridge 資料（含 chain-neutral frozen signed bytes envelope）、F05 fixtures、F03 宣告。
- Depends on: F01, F05
- Files: `crates/plugins/solana-cctp/src/{lib.rs,task.rs,program.rs,ata.rs,message.rs,instruction.rs,event.rs,fee.rs}`, `crates/plugins/solana-cctp/tests/{solana_cctp_ata,solana_cctp_instruction,solana_cctp_codec,solana_cctp_event,public_surface}.rs`
- R#: R1, R2, R4, R5, R12, R13, R14
- Done when: ATA 缺／mint 錯／owner 錯／非原生 USDC 均拒且零 burn 指令；instruction layout 與 event/message 抽取由獨立向量核對；租金與鏈費明確、未知不填零；不可產生其他 program 或代建 ATA 指令；本地驗簽錯身分／bytes 拒絕；無網絡直接呼叫；solana-tx 舊檔與舊測試不變。
- Verify: `cargo test --locked --offline -p uniclaviger-solana-cctp`

### I05 signer-client plugin：EVM ECDSA 與分 slot 身分驗證（R9, R10, R20）
- Group: implementation
- Contract: no
- Contract outputs: Unix sign socket client 擴展 versioned protocol v2 的 EVM ECDSA request/response 與每 slot `GetIdentity`／capability 查詢；請求綁 scheme、chain、slot、expected public identity、digest；v2 client 對 v1-only signer 得明確 protocol-version／unsupported-capability 而非降級；拒絕錯 scheme／chain／slot／身分不符／鎖定／離線；保留 v1 Ed25519 舊流程；不依賴 OpenSSL、不讀 key file、不碰 control socket。
- Contract inputs: F02 signer protocol 資料、F03 signer capability 宣告。
- Depends on: F02
- Files: `crates/plugins/signer-client/src/{lib.rs,protocol.rs,client.rs}`, `crates/plugins/signer-client/tests/{signer_client,public_surface}.rs`
- R#: R9, R10, R20
- Done when: v1/v2 framing 與版本協商固定向量；跨 slot／scheme／chain／expected identity 互換全部拒；v2→v1 明確拒絕不降級；舊 `prepare_sign_request` 與 public_surface 邊界不變；無 secrets 與 control 形狀。
- Verify: `cargo test --locked --offline -p uniclaviger-signer-client`

### I06 openssl-signer plugin：受保護加密 EVM key、ECDSA 簽章與本地驗簽（R10, R20）
- Group: implementation
- Contract: no
- Contract outputs: 受權限保護的加密 EVM（secp256k1）PKCS#8 key file 讀取（正規檔、非 symlink、owner、0600、父目錄 0700、大小上限）、ECDSA sign、本地驗簽／公鑰與地址核對、passphrase zeroize、key-file snapshot 變更偵測；slot 分離；OpenSSL 能力探測加 secp256k1（缺能力時 EVM 畫面 fail-closed，Ed25519 舊行為不變）；禁止明文 key；舊 Ed25519 解密／簽名／驗簽 API 不變。
- Contract inputs: F02 signer protocol 資料、既有 `openssl-signer` 模組。
- Depends on: F02
- Files: `crates/plugins/openssl-signer/src/{lib.rs,key_store.rs,task.rs,control.rs}`, `crates/plugins/openssl-signer/tests/{key_store,evm_key}.rs`
- R#: R10, R20
- Done when: 明文 PEM／未加密／錯類型 key 拒；權限／inode／mtime／size 變化清鑰；ECDSA 簽章與獨立公開向量互驗，錯 digest／錯 expected identity 拒；passphrase 路徑 zeroize；Ed25519 舊測試與符號不變。
- Verify: `cargo test --locked --offline -p uniclaviger-openssl-signer`

### I07 Signer Host：EVM slot unlock／lock／status／sign capability（R10, R20）
- Group: implementation
- Contract: no
- Contract outputs: 沿用 `uniclaviger-signer` 操作入口新增 v2 control protocol 的 EVM slot unlock／lock／status／sign capability，與 Solana slot 分開 key file、解鎖狀態、核身與 audit；status 只回公開 identity、scheme、chain、locked/unlocked、capability summary；舊單 key 啟動等價單一 Solana slot，舊 unlock／lock／status invocation 保持 Solana-only，缺 slot 不可猜測；解鎖 A 不產生 B capability；request 的 chain、scheme、slot、public identity 必相符；不當 bridge orchestrator／RPC client、不共享解鎖權、不自動簽送。
- Contract inputs: F02 signer protocol 資料、I06 openssl-signer 公開 API。
- Depends on: F02, I06
- Files: `crates/host/signer/src/{lib.rs,engine.rs,server.rs,main.rs,host_internal.rs}`, `crates/host/signer/tests/{engine,e2e,keychain_unlock,support/mod}.rs`
- R#: R10, R20
- Done when: 只解鎖 Solana 要求 EVM 簽署、或 signer 回報與預覽不同身分均拒；兩 slot 分開鎖定／逾時／失敗計數／cooldown／audit；舊單 key 命令、socket 權限、peer UID、v1 行為與測試不變；輸出與 audit 無 key／passphrase。
- Verify: `cargo test --locked --offline -p uniclaviger-host-signer`

### I08 store plugin：bridge record 與每步 preview／CAS 持久化（R8, R9, R12–R16, R19）
- Group: implementation
- Contract: no
- Contract outputs: 兩個獨立 task／namespace：`BridgeRecordTask` 對 `bridge-transfers/v1/<transfer-id>` 持久化 durable transfer record、每步狀態、last-known facts 與已完成步驟；`BridgePreviewTask` 對 `bridge-previews/v1/<digest>` 持久化單步 300 秒 preview、claim、frozen signature 與 terminal outcome；沿用既有 lock/CAS task 語義做並發一次 claim／一次 sign 原子轉移；兩者只以 checked transfer-id／step digest 相連，record 或 preview 缺失回報 unavailable 不重建猜測；新 session 無本機 preview、無 signer、signer 鎖定時可讀 record；corruption、版本不符、symlink、半寫入、重啟後 claim 全部拒絕；不改寫 unknown 為 failed／completed、不寫第二份真相、不存秘密。
- Contract inputs: F01 transfer record／preview 型別、F03 兩個 bridge store task 與 authority 宣告。
- Depends on: F01, F03
- Files: `crates/plugins/store/src/{lib.rs,bridge.rs,bridge_preview.rs}`, `crates/plugins/store/tests/{bridge_store,public_surface}.rs`
- R#: R8, R9, R12, R13, R14, R15, R16, R19
- Done when: 雙程序競態只有一次 claim 成功；CAS revision 衝突、跨步重用／過期、重開可讀 last-known facts、未知保留查證線索均測試；兩 namespace 分離、各自 authority 唯一、互相不能推進業務狀態；既有 binding 與 position preview 檔案格式／namespace／authority 測試不變；private helper compile_fail 邊界保留。
- Verify: `cargo test --locked --offline -p uniclaviger-store`

### I09 CLI Host 橋接命令組裝與正式入口（R1–R19）
- Group: implementation
- Contract: no
- Contract outputs: `uniclaviger` CLI 新增 routes、quote、prepare、approve、burn、status、resume/reattest、receive 入口與 Host 唯一流程／record 寫入者；注入 clock、RPC（Solana 與兩 EVM profile 各自 endpoint）、Iris、兩個 bridge store task、signer、chain adapters；依 task outcome 接線與單一輸出、退出碼；寫入預設 simulate-only，只有 `--execute --confirm-digest` 進入該步提交；正式入口只接受 Ethereum Mainnet、Arbitrum One、Solana mainnet-beta；execute 前重讀、重算、重模擬與核身；fail-closed 拒絕未知／錯端／未保存 preview；不直呼 plugin pure function、不讀 key、不把 yes／stdin／env 當授權、不在 submit unknown 重燒、不暗換端點、不以時間或背景工作改狀態；Host runner 實作 bounded retry／backoff／Iris 等候上限，狀態機只收 typed `AttestationPending/Ready/Expired`。
- Contract inputs: F01–F04 契約、I01–I08 的公開 task API、既有 Host 生命週期／authority 機制。
- Depends on: I01, I02, I03, I04, I05, I06, I07, I08
- Files: `crates/host/cli/Cargo.toml`, `crates/host/cli/src/{main.rs,lib.rs,bridge_cli.rs}`, `crates/host/cli/src/host/{mod.rs,bridge.rs,bridge_read.rs,bridge_write.rs,endpoint.rs}`, `crates/host/cli/tests/{bridge_cli,bridge_modes,bridge_flow,bridge_execute,bridge_status,bridge_resume,bridge_endpoint,bridge_fault}.rs`, `crates/host/cli/tests/bridge_support/{mod.rs,rpc.rs,iris.rs,clock.rs,signer.rs,store.rs,wire.rs}`
- R#: R1–R19
- Done when: 四條路線×Standard/Fast 樣本經替身流通；預設與 `--simulate-only` 零 signer／sign／status／preview 寫入，只有一次 simulate；Iris 等候／限流不影響既有 burn 查詢與領取；故障注入（burn 後中斷、Iris 等待、Fast 證明過期、目的鏈缺 gas、領取提交後斷線）重啟可按原筆續辦且同一筆只有一次有效 burn；第三方已領取不再送、只有已消耗無入帳證據顯示待核對；相同預覽並發最多一次認領一次簽名；本地驗簽失敗零廣播；查詢與續辦無 signer、原 session、原 preview 可區分全部狀態；舊 read/bind/position CLI 行為與 `position_cli.rs` 不變。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_cli --test bridge_modes --test bridge_flow --test bridge_execute --test bridge_status --test bridge_resume --test bridge_endpoint --test bridge_fault`

### I10 六項跨鏈 skills 與 plugin 清單／validator（R17, R20）
- Group: implementation
- Contract: no
- Contract outputs: 六項跨方向共用 skills：查價預檢（quote/precheck）、授權（approve）、burn、狀態（status）、復原（resume/reattest）、領取（receive）；各可獨立進入，列明輸入、只讀或寫入、停止點、錯誤與下一步；以「查進度」或「續辦」進入不觸發新 burn；只引導使用者到獨立 signer 解鎖（分 slot），不索取 key／口令；更新 `plugin.json`、`package.json`、`.muse-plugin`、`.claude-plugin`、`.codebuddy-plugin`、`.agents` marketplace 文件與 `scripts/validate-agent-plugin.py` 期望清單（原六項保留、加新六項；validator 要求英文 body、frontmatter 標準化仍滿足）。
- Contract inputs: F04 凍結 CLI 語法／endpoint 鍵／輸出契約、既有六項 skills 與 manifest 格式。
- Depends on: F04
- Files: `skills/uniclaviger-bridge-{precheck,approve,burn,status,resume,receive}/SKILL.md`, `plugin.json`, `package.json`, `.muse-plugin/plugin.json`, `.claude-plugin/{plugin,marketplace}.json`, `.codebuddy-plugin/{plugin,marketplace}.json`, `.agents/plugins/marketplace.json`, `scripts/validate-agent-plugin.py`
- R#: R17, R20
- Done when: 六份 skill 各自含輸入／唯讀或寫入／停止點／錯誤／下一步與公共 RPC 揭露；不索取秘密、不含 CJK body、描述與 frontmatter 合規；validator 全綠且既有六份 skill 內容不被改壞（除必要清單描述）；以 status／resume 進入不觸發 burn 的敘述與 CLI 契約一致。
- Verify: `python3 scripts/validate-agent-plugin.py`

### I11 文件、輸出／signer 邊界與 R20 相容套件（R10, R17–R20）
- Group: implementation
- Contract: no
- Contract outputs: 文件同步（docs 索引、CLI 參考、security、signing 雙 slot 與 key 規則、architecture、getting-started、README、CHANGELOG、docs/bridge.md）與離線相容／邊界測試：橋接輸出文件對 CLI 實際說法、退出碼與 JSON 契約一致（`bridge-output/v1`）；舊命令與 `tx-output/v2`、舊 signer 行為、舊查詢／position 測試全保留；CLI 不連結 OpenSSL、不讀 key、不碰 control socket；EVM 設定不誤用 Solana 設定；橋接差異與未證實事項（主網真實簽送、實際到帳、公共 RPC 穩定度只作上線後觀察）明確記錄；不新增通用測試框架，只加本計劃業務文件／邊界測試。
- Contract inputs: F04 輸出契約、I09 Host CLI、既有 `position_docs`／`boundaries`／`signer_boundary_audit` 測試模式。
- Depends on: I09
- Files: `docs/README.md`, `docs/cli.md`, `docs/security.md`, `docs/architecture.md`, `docs/getting-started.md`, `docs/signing/{README,signer-host,key-generation,limits}.md`, `docs/bridge.md`, `README.md`, `CHANGELOG.md`, `crates/host/cli/tests/{bridge_docs,bridge_compatibility}.rs`, `crates/host/cli/tests/{boundaries,signer_boundary_audit,write_boundaries}.rs`
- R#: R10, R17, R18, R19, R20
- Done when: 文件與 CLI／schema／退出碼／signer 雙 slot 契約一致；邊界掃描確認無新跨層依賴、無 plugin 互依、無 Host 直呼 pure helper、無秘密輸出；R20 舊有綁定、查詢、四個倉位動作、signer 鎖定與橋接正反例可離線重跑全綠；未證實事項逐條記錄。
- Verify: `cargo test --locked --offline -p uniclaviger-host --test bridge_docs --test bridge_compatibility --test boundaries --test signer_boundary_audit --test write_boundaries`; 以及 `cargo fmt --all -- --check`, `cargo test --locked --offline --workspace --all-targets --workspace --doc`

### I12 主任獨立驗收與 R1–R20 證據（R1–R20）
- Group: implementation
- Contract: no
- Contract outputs: Director-only 計劃紀錄與獨立驗收：`plans/20261228T1258Z-cross-chain-bridge/{acceptance,amendments,README}.md`、`plans/README.md` 狀態更新、去識別化證據；逐條 R1–R20 記下前置／輸入／動作／預期／查證方式、測試證據與未證實事項；不改 production 或舊向量。
- Contract inputs: I09、I10、I11 結果；需求／架構原文。
- Depends on: I09, I10, I11
- Files: `plans/20261228T1258Z-cross-chain-bridge/{acceptance,amendments,README}.md`, `plans/README.md`
- R#: R1–R20
- Done when: 離線隔離環境重跑 fmt/check/workspace all-targets/doc 全綠；四條路線 Standard/Fast、所有故障注入、第三方已領取、雙 slot 交叉測試、舊命令回歸與輸出契約逐條有證據；主網真實簽送／實際到帳／公共 RPC 穩定度只列上線後觀察，不冒充已證實；無 P1／排除項混入。
- Verify: 隔離環境 `cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --all-targets`、`cargo test --locked --offline --workspace --doc`

**implementation 並行度**：foundation 合併後 I01、I02、I03、I04、I05、I06、I08、I10 八項可同時開工；I06 完成後 I07 可加入並行（最大並行度 8）。唯一必要串行邊為 I07←I06、I09←I01..I08、I11←I09、I12←I09,I10,I11。

## R1–R20 覆蓋對照表

| R | 前置契約 | 實作 T | 主要查證 |
|---|---|---|---|
| R1 | F01, F05 | I01, I02, I03, I04, I09, I11, I12 | 四路線×Standard/Fast 樣本與最終兩端交易／收款人／實扣費／淨入帳回報 |
| R2 | F04, F05 | I01, I03, I04, I09, I11 | 未批網路、錯 RPC 網路、USDC.e／假幣簽名前拒；兩 EVM 公共預設與 endpoint 優先序、首個非空無效拒絕、Solana 設定不誤用、限流保留進度、公共 RPC 揭露 |
| R3 | F01 | I01, I02, I09 | 六位小數精確、零／負／超精度／>10M 拒絕、上限本身通過、淨額>0 |
| R4 | F01, F05 | I01, I03, I04, I09 | 錯格式、零地址、錯鏈、ATA mint/owner、ATA 不存在 burn 前停止 |
| R5 | F01, F05 | I01, I02, I03, I04, I09 | 餘額／鏈費／租金不足、pause／freeze、未知關鍵資料標 unknown 並停止 |
| R6 | F01 | I02, I03, I04, I09 | 報價分列、時間與單位、未知不填零、approve 成本 |
| R7 | F01, F04 | I01, I02, I09 | 省略模式 Standard、Fast 額度／降速、額度不足或估費超限停止並提供重報價、提交後 Standard 並列請求與實際模式、不重燒 |
| R8 | F01, F03, F04 | I01, I08, I09 | 預設零簽送、可模擬只模擬一次、前置未完成不得執行、無可用 digest、approve/burn/receive 不互相代表 |
| R9 | F01, F02, F03, F04 | I01, I05, I06, I07, I08, I09 | digest 缺失／錯誤／過期／已用／跨步／滿 300 秒、--yes/stdin/env、欄位變更失效、執行前重讀重算重模擬核身、並發一次 claim／一次簽、驗簽失敗零廣播、Iris 5 分鐘不影響資格 |
| R10 | F02, F03 | I05, I06, I07, I09, I11, I12 | 無秘密輸出、獨立 signer 簽名、加密 key 檔、兩 slot 分離解鎖、v1/v2 相容與交叉測試拒絕、錯帳戶／鏈／scheme／鎖定／離線停止 |
| R11 | F01 | I01, I03, I09 | 足額 allowance 略過、不足只批指定 spender 本次額度、殘留授權與風險顯示、不自動 revoke |
| R12 | F01, F03 | I01, I03, I04, I08, I09 | 廣播前可識別請求、廣播後公開 tx 識別、未知禁止自動再 burn、確定失敗才另模擬確認 |
| R13 | F01 | I01, I02, I03, I04, I08, I09 | 無 signer／原 session status 全狀態可區分、逾時限流保留 last-known、不推斷資金丟失 |
| R14 | F01, F05 | I01, I02, I03, I04, I09 | domain／資產／金額／收款／事件／message 綁定、錯置／無效／過期／超界／他筆替換證明拒領 |
| R15 | F01, F03 | I01, I02, I07, I08, I09 | 五種故障注入後重啟按原筆續辦、只對未完成步驟重新模擬確認、全程一次有效 burn |
| R16 | F01 | I01, I03, I04, I09, I11 | 第三方已領取／重複 resume 不再送；只有已消耗缺入帳證據顯示待核對；管制阻塞提供憑據與人工指引、不承諾退款 |
| R17 | F04 | I10, I09, I11, I12 | 六 skills 獨立進入、輸入／唯讀寫入／停止點／錯誤／下一步、不索取秘密、既有 Kamino 與 signer 行為不變 |
| R18 | F01, F04 | I09, I11 | text/JSON 固定樣本 stdout/stderr/退出碼、每份一 JSON、精確十進位、null 加原因、當步 vs 全程、兩端 tx；`bridge-output/v1` 獨立、舊 tx-output/v2 不變 |
| R19 | F01, F03 | I01, I08, I09, I11, I12 | 無本機 preview 且 signer 鎖定的新 session 查詢續辦、多訊息／多候選、第三方已領取、不重做 approve/burn、不自動簽送、請求不明保留 unknown |
| R20 | F01, F02, F04 | I05, I06, I07, I09, I10, I11, I12 | 離線重跑舊綁定／查詢／四倉位／signer 鎖定與橋接正反例；舊命令／輸出契約不變；JSON 與退出碼文件一致；未證實事項列表 |
