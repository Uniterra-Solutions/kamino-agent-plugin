# uniclaviger CCTP V2 跨鏈橋宏觀架構（2026-12-28）

董事長已於 2026-12-28 定案（照方案：一個 evm plugin 加 Ethereum Mainnet／Arbitrum One 兩個 immutable profiles）。

由架構設計司司長提交，主任彙總寫入。基線 main `e0d17e7` 的五層架構。Object 是受驗證的 route、quote、transfer record、CCTP message／attestation、交易與結果；Operation 是純額度、domain、地址、費用及證明核對；Task 依序推進預檢、approve、burn、attest、receive、status、resume；Actor 是 CLI Host（唯一流程及持久化寫入權）與 Signer Host（只持有簽名能力）。

## data

新增跨鏈資料模型及修改 signer／output 共用契約：受限 route 和 chain-domain、原生 USDC amount、Standard／Fast quote、付款人及收款人、CCTP burn message、Iris attestation、逐步 simulation receipt、transfer record、狀態與下一步、EVM transaction、Solana transaction、精確十進位輸出及錯誤原因。transfer record 保存來源 request identity、burn tx identity、message identity、已核對的 domain／amount／recipient、每步狀態與最後已知事實，讓新 session 不依賴本機 preview。

修改 signer protocol data，加入明確 Ed25519 與 EVM ECDSA scheme、chain identity、key-slot identity、capability；兩類 slot 的 public identity、unlock state、sign request 必須互斥核對。私鑰及口令不可進入 CLI、agent、skills、預覽、紀錄或錯誤。

Signer boundary：保留 v1 Ed25519/Solana-only wire contract，新增帶 scheme、chain、slot、expected identity、digest、capability 的 v2 envelope。舊單 key 啟動等價單一 Solana slot，v1 client 不得取得 EVM capability。v2 client 對 v1-only signer 得明確 protocol-version／unsupported-capability，不能降級成另一 slot 或 scheme；v2 signer 對 v1 request 只在 Solana-only 條件成立時接受。unlock／lock／status 舊單 key invocation 保持 Solana-only；新增 slot 參數只屬 v2 入口，缺 slot 不可猜測。CLI Host 只見 signer-client，Signer Host 以兩個互斥 slot 管理解鎖和核身；兩端均可讀受權限保護的加密私鑰檔，禁止明文落檔。

- 存在功能：跨邊界純資料與 checked constructors。
- 被誰使用：所有 component、plugin、Host、Signer Host。
- 不應該做什麼：RPC、Iris、clock、retry、ABI 判斷、風險判斷或 I/O；不得以可選欄位代替「未知」原因。

## components

### task-contract（改動）

- 存在功能：宣告跨鏈抽象 task 的輸入、answer、result classification、write authority 及 signer capability，不含 chain 或 plugin 名稱。
- 被誰使用：bridge-transfer 與 CLI Host wiring。
- 不應該做什麼：實作 CCTP、EVM、Solana、Iris、輸出格式或判斷 helper。

### bridge-transfer component（新增）

- 存在功能：以有限狀態機承接跨鏈本質規則；狀態包括 route／amount precheck、quote、approve needed／skipped、burn simulation／confirmed／unknown、attestation pending／expired／ready、receive simulation／confirmed／unknown、completed、manual intervention。每寫步驟有獨立 digest、claim、核身、重模擬及明確確認；status／resume 只還原已完成步驟，絕不產生新 burn。
- 被誰使用：CLI Host 只呼叫此 task，將各 plugin task 的 typed answer 交回它作 table lookup。
- 不應該做什麼：命名 plugin、讀網路或 clock、直接呼叫純函數、把 retry／backoff／Iris 等候時間放入狀態機、自動代簽代送或猜測未知結果。

### terminal plugin（改動）

- 存在功能：擴展橋接 argv/refusal matrix、text/JSON projection、exit code 及 sensitive-output scan；橋接固定使用獨立 schema `bridge-output/v1`（不修改 `tx-output/v2`），text 與 JSON 均由同一 sealed bridge report 投影，實作 R18 每次一份 JSON、精確十進位字串、null 加原因、submitted true／false／unknown、全程狀態、兩端 tx identity 和下一步。
- 被誰使用：CLI Host 入口及輸出 wiring。
- 不應該做什麼：解析交易或作業務判斷、把缺值填成零、輸出私鑰、助記詞、完整 signed transaction、socket path 或 RPC credential。

## plugins

### cctp plugin（新增）

- 存在功能：封裝 CCTP V2 protocol constants、route/domain allowlist、原生 USDC、burn amount／fee bounds、message decoding and binding、Iris public attestation、Standard／Fast quote and mode result。
- 被誰使用：Host 接到 bridge-transfer，並由 chain adapters 提供 wire facts。
- 不應該做什麼：建 EVM 或 Solana transaction、簽名、廣播、決定 CLI confirmation 或依賴另一個 plugin。

### evm plugin（新增，Ethereum Mainnet 與 Arbitrum One 以不可互換 profiles 實例化）

- 存在功能：封裝 EVM public RPC、chain-id verification、native USDC、TokenMessengerV2／MessageTransmitterV2／spender allowlist、allowance、nonce、gas、calldata、receipt、event extraction 及 EVM transaction encoding；每 profile 各自核對 endpoint，flag 優先於該網路設定，再採該網路 public default，首個非空無效即拒絕。
- 被誰使用：Host 將對應 profile answers 交給 bridge task 及 EVM signer task。
- 不應該做什麼：讀 Solana 設定、暗換 RPC、支援任意 contract call、EVM↔EVM、其他資產或無限 allowance，也不持有私鑰。

Endpoint boundary：P0 僅接受 network-specific flag、environment variable、public default。Ethereum：`--ethereum-rpc-url` → `UNICLAVIGER_ETHEREUM_RPC_URL` → Ethereum public default；Arbitrum：`--arbitrum-rpc-url` → `UNICLAVIGER_ARBITRUM_RPC_URL` → Arbitrum public default；Iris：`--iris-url` → `UNICLAVIGER_IRIS_URL` → Iris public default。每層取第一個非空值；第一個非空格式無效即拒絕，不落到下一層或另一網路。Solana 的 `--rpc-url`／`UNICLAVIGER_RPC_URL`／network 設定完全不參與 EVM resolution；不使用 config file endpoint keys，也不以通用 rpc-url alias 作 fallback。

選一個 plugin 加兩個 immutable profiles，取代兩個 EVM plugins：好處是共用 ABI、gas、nonce 實作，並以 route id、chain-id、contract addresses 和每網路 fixtures 保持獨立驗收；代價是需以 profile 與 wiring tests 證明兩網路不串線。兩個 plugin 的替代方案有更強編譯隔離，但複製同一套 accidental complexity。

### solana-cctp plugin（新增）

- 存在功能：封裝 Solana CCTP V2 program/account layout、原生 USDC mint、USDC ATA owner/mint 檢查、event account、message extraction、burn／receive instruction planning、fee/rent checks、Solana transaction encoding 及針對該筆 frozen bytes 與預期 Ed25519 identity 的本地驗簽。
- 被誰使用：Host 與既有 rpc、tx-submit adapters 接線（簽名完成後只交付 chain-neutral frozen signed bytes envelope 給 tx-submit 公開 task）。
- 不應該做什麼：建立不存在的 ATA、代付目的鏈、接受其他 mint、簽名或廣播，也不帶入 Kamino assumptions；不改既有 KLend-only solana-tx InstructionKind／program allowlist／compile 路徑（CCTP instruction 不加入 KLend enum）。

Solana boundary：solana-tx 維持 KLend-only enum、allowlist、compile 和公開 task 不變。solana-cctp 自帶 CCTP instruction/message/account 編碼及本地 Ed25519 frozen-bytes 驗簽，完成後交 chain-neutral frozen signed bytes 給 tx-submit。若需型別擴展，只在 data／tx-submit 加向後相容 raw-transaction variant，不讓 tx-submit 解析 CCTP 或決定 bridge state。

### signer-client 與 openssl-signer plugins（改動）

- 存在功能：signer-client 擴展同一 Unix signer protocol 的 EVM ECDSA request/response；openssl-signer 擴展受權限保護的加密 EVM key 讀取、ECDSA signing、local verification 和 zeroization。每個 request 綁定 scheme、chain、slot、expected public identity 和 digest。
- 被誰使用：CLI Host 使用 signer-client；Signer Host wiring 使用 openssl-signer。
- 不應該做什麼：讓 CLI 或 agent 讀 key file、Ed25519/ECDSA 互用、因一個 slot 已解鎖而授權另一個 slot、回退另一帳戶或簽名類型。

### store plugin（改動）

- 存在功能：分成兩個 task、兩個不重疊 namespace，由同一 CLI Host actor 持有唯一寫入權。BridgeRecordTask 對 `bridge-transfers/v1/<transfer-id>` 做 durable transfer record 的 create、CAS update、status facts 及已完成步驟記錄，負責跨 session 查詢和續辦；BridgePreviewTask 對 `bridge-previews/v1/<digest>` 做單一步驟的 300 秒 preview、claim、frozen signature 與 terminal outcome，不得改寫 transfer record 的業務狀態。兩個 task 各有獨立 HostExclusiveBridgeRecordWrite／HostExclusiveBridgePreviewWrite authority；record 與 preview 只以 checked transfer-id／step digest 相連，任一缺失回報明確 unavailable，不能重建或猜測。
- 被誰使用：CLI Host 以 store task 使用；status／resume 可在無 signer、無原 session 下讀取。
- 不應該做什麼：自行推進 bridge state、共用 namespace、寫第二份真相、把 submit unknown 改成 failed／completed、保存秘密；plugin 或 Signer Host 不得持有 authority 或推進 business state。

### rpc／tx-submit plugins（改動，additive）；solana-tx 不改

- 存在功能：提供通用 transport、simulation、send、status、same-bytes replay protection、signature verification，既有 Solana 行為保持不變；只在必要時於 data／tx-submit 加向後相容的 chain-neutral raw-transaction variant。
- 被誰使用：Host wiring 及 chain adapters 透過 task contract 使用。
- 不應該做什麼：知道 CCTP business state、直接決定 approve／burn／receive、解析 CCTP、改變舊 Kamino endpoint 和 simulation semantics，或改動 solana-tx 舊 KLend 路徑。

## host

### CLI Host（改動）

- 存在功能：新增 routes、quote、prepare、approve、burn、status、resume／reattest、receive 入口，注入 clock、RPC、Iris、store、signer 及 chain adapters，按照 task outcome 接線，並成為 transfer record 唯一寫入者。寫入預設 simulate-only，只有 execute 加 confirm-digest 可進入該步提交；正式入口只接受 Ethereum Mainnet、Arbitrum One、Solana mainnet-beta。
- 被誰使用：使用者、六項 skills，以及 Signer Host 的公開 Unix protocol。
- 不應該做什麼：直接呼叫 plugin pure function、讀 key、把 yes／stdin／env 當授權、在 submit unknown 時重燒、以時間或背景工作改變 task state，或暗換端點。

### Signer Host（改動）

- 存在功能：沿用同一 uniclaviger-signer 操作入口，增加 EVM slot 的 unlock／lock／status／sign capability，與 Solana slot 分開保存、解鎖、核身及 audit；兩端都可由 signer 讀取受權限保護的加密私鑰檔，禁止明文落檔。解鎖 A 不產生 B capability，request 的 chain、scheme、slot、public identity 必須相符。
- 被誰使用：CLI Host 的 signer-client 及本地 operator。
- 不應該做什麼：變成 bridge orchestrator 或 RPC client、共享解鎖權、自動簽送、猜測 route 或 digest。

六項 skills 是 Host-facing package artifacts：quote/precheck、approve、burn、status、resume/reattest、receive，各列輸入、只讀或寫入、停止點、錯誤與下一步；不得索取 key／口令，status 或 resume 不得觸發 burn。

## 必要契約邊界、取捨與風險

component 只認識 plugin answers，plugin 不被 component 命名，所有 wiring 集中 Host。transfer record 由 Host 的 store task 唯一寫入。Host 只呼叫 task，branches 由 task table lookup 決定，clock、retry、rate limit 不進 business state machine。

每步 digest 綁定 route、chain、account、recipient、amount、mode、fee bound、message identity、signer slot 和 scheme。Burn 唯一性由 durable record、CAS claim、來源 message identity 和鏈上 event proof 保證；receive 冪等性由 destination consumed event、recipient、amount、message hash 和入帳證據保證。Iris 只證明 attestation facts，不能單獨證明 burn 或 receive 完成；缺證據只能是 pending／unknown／manual intervention。

一個 EVM plugin 加兩個 profiles 的代價是必須有獨立 profile fixtures 和串線 rejection tests。以 durable record 續辦取代本機 preview 的代價是要處理 store corruption、unknown broadcast 及人工處置，不提供退款保證。共用 signer 入口和兩個獨立 slots 已按 D4a 採用；兩端允許 signer 讀取受權限保護的加密檔、禁止明文落檔，已按 D4b 採用。

主要風險：Iris 永不簽證明、來源廣播 unknown、Fast 額度或 finality 改變、公共 RPC 限流、第三方先領取、store 損壞，以及只取得部分 event／receipt。系統保留事實，不把它們改寫成失敗或完成。

Output boundary：橋接固定使用 `bridge-output/v1`，與僅供四個倉位命令的 `tx-output/v2` 分離；日後若要合併需另開相容性裁決。R11 首版只在報告列出仍有效 allowance、指定 spender、風險及人工處置指引，不自動 revoke（清理屬 P1）。D9 不新增 devnet／testnet 分支；正式入口維持 Ethereum Mainnet、Arbitrum One、Solana mainnet-beta；驗收在離線受控環境以替身 RPC／Iris、測試 signer、固定 fixtures、clock 及故障注入完成；主網真實簽送、到帳時間、public RPC 穩定度只作上線後觀察，不列 release gate。

## R1–R20 承接

R1 data、cctp、evm、solana-cctp、bridge-transfer、terminal。R2 route data、evm profiles、solana-cctp、Host endpoint policy。R3 checked amount data 與 bridge-transfer policy。R4 address／ATA constructors 與 chain plugins。R5–R7 cctp quote、chain fee facts、bridge-transfer gates、terminal。R8–R9 bridge-transfer simulation/digest/CAS 與 Host execute gate。R10 signer data、signer-client、openssl-signer、Signer Host、CLI boundary。R11 evm allowance task 與 approve policy。R12 tx-submit、durable record、unknown handling。R13、R15、R16、R19 transfer record、attestation、status/resume、destination proof。R14 message binding data、cctp、兩 chain adapters。R17 六項 skills、Host routing、既有 task contract。R18 terminal、bridge output data、CLI exit contract。R20 Host compatibility suite、既有 tests、signer boundary audit、離線 acceptance。

## 明確不做

不做 USDC.e、wrapped token、其他資產、同鏈或 EVM↔EVM、其他橋、swap、自動拆單、批次、任意 message/hooks/contract call、託管、代付、背景自動簽名、代建 ATA、租金回收、授權清理、歷史多筆 UI、限時通知、退款承諾或到帳時間保證。
