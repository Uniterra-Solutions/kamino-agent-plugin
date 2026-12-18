# Kamino Agent Plugin｜Withdraw 與 Stake 交易能力（需求草案）

## 問題與目的

現有 CLI（`bind`、`view`、`unbind`、`query`）是唯讀的錢包地址綁定與持倉查詢工具。原 `plans/20261217T1514Z-wallet-positions` 明定不含交易建立及發送；本計劃為新增的寫入交易能力做架構設計，**本輪只交付 plan，不實作交易功能、不改 main、不改版本號**。

董事長要求支援基本的 withdraw 與 stake 交易，並加入兩項方向：

1. **OpenSSL 加密私鑰儲存**：私鑰以 OpenSSL 支援的加密格式保存，並評估安全解密、Ed25519 簽名、passphrase 提供方式與零化。
2. **CLI 不讀取金鑰就送交易**：CLI／Host 只建立未簽交易，把待簽訊息交給獨立的 signer 流程，取回簽名後再送出；「CLI 不讀金鑰」必須是可測試、可證明的邊界，不只是口號。

本計劃的 requirement owner 是產品規劃司司長、architecture owner 是架構設計司司長、implementation owner 是軟件開發司司長；stage 由 `draft` 起。未經董事長批准，不開始寫入交易的實作。

## 使用者與情境（提案）

以下情境是設計提案，產品範圍與人為門檻須由董事長裁決。

1. **Earn Vault 提款**：使用者指定一個 Earn Vault 與份額（或全部份額）。CLI 先顯示錢包、網路、金庫、份額、預估收到的標的數量與匯率時點、將建立的代幣帳戶、租金與手續費、以及任何必要的 farm unstake；經明確二次確認後才簽名與送出。確認後顯示簽名、slot、實際結果或未確認原因。
2. **Farm stake**：使用者指定一個非 delegated 的 Kamino farm、stake token mint 與份額。CLI 顯示 farm、mint、份額、是否建立 UserState（租金）、refresh 指令與費用；確認後簽名、送出、確認。共享份額被鎖定或質押期間不可提領的風險須在確認畫面明示。
3. **Unstake 與提領冷卻**：使用者對已質押份額發起 unstake 後，份額進入 pending withdrawal 並開始 farm 的 cooldown；冷卻結束後才可執行 withdraw-unstaked。CLI 顯示鏈上可提領時間，不以本機等待迴圈假裝完成。
4. **簽名者不可用或不匹配**：沒有可用 signer、signer 公鑰與確認的錢包不符、signer 拒絕或 passphrase 錯誤時，停止於簽名之前或之後，不送出、不改動唯讀 binding，回報固定錯誤與下一步。
5. **唯讀命令不變**：`bind`、`view`、`unbind`、`query` 的行為、輸出與「不簽名、不送交易」保證完全保留。

## 納入及暫不納入範圍（提案，待董事長裁決）

官方來源證據見 `architecture.md` §2：Kamino Transactions API（KTX）只有 kvault 與 klend 的 deposit／withdraw／borrow／repay；Liquidity withdraw 只有 SDK 的 all-shares 流程；Farms stake 只支援非 delegated farm。據此提出以下分階段範圍。

| 階段 | 納入 | 官方機制與限制 |
|---|---|---|
| P0（建議首版） | **Earn Vault（KVault）withdraw**：全數或部分份額贖回，標的代幣進入錢包 ATA；包含 vault 的 delegated share farm 所需 unstake（若該 vault 有 farm） | KTX `POST /ktx/kvault/withdraw` 或本地 `kvault` withdraw 指令；SDK 的 `withdrawIxs` 以 shares 計；不處理提款佇列 |
| P0（建議首版） | **非 delegated Farm 的 stake、unstake、withdraw-unstaked** | Kamino Farms 指令；`stakeIx` 收 base-unit u64；`unstakeIx` 收 WAD-scaled u128；withdraw-unstaked 須 cooldown 後才成功 |
| P1 | **Liquidity strategy withdraw-all**（只支援全部份額，不支援部分） | 只有 SDK `withdrawAllShares`，無 KTX；需 compute budget、ATA、minimal LUT，帳戶多 |
| P1 | **KLend reserve 即時 withdraw**（錢包 cToken 贖回，不含 obligation collateral 或提款佇列） | KTX `POST /ktx/klend/withdraw` 或本地 klend 指令；只接受即時可用流動性 |
| 暫不納入 | deposit、borrow、repay、Multiply、Omni、private credit、swap／limit order | 不在本次「基本 withdraw 與 stake」要求內 |
| 暫不納入 | Kubernetes／VM 以外之 KMNO 治理質押；delegated farm 獨立 stake | Kamino 文件與 IDL 的 `stakeIx` 只支援非 delegated farm；delegated farm 的份額記帳在 KLend／KVault 的 deposit／withdraw 流程內；KMNO 治理質押不在這兩個程式介面內 |
| 暫不納入 | 部分 Liquidity withdraw、KLend 提款佇列（enqueue/cancel/withdraw queued）、KLend obligation collateral withdraw、reward harvest／claim、批次交易、任意 instruction builder | 文件明示隊列指令未有完整公開 SDK helper；本輪不做 |
| 暫不納入 | devnet／testnet 寫入、多錢包批次、硬體錢包實作（列未來 signer 選項） | 與現有 CLI 一致只支援 mainnet-beta；硬體錢包只保留協議接口評估 |

**重要限制**：KVault 提款在流動性不足時可能無法即時完成；本計劃不自動建立提款佇列票據。Farm 的 unstake 與 cooldown 後提領是不同交易；stake 的份額移至 farm 後不可在冷卻前提領。任何寫入交易一經鏈上確認即不可撤回。

## 優先次序

| 次序 | 使用者可以完成的事 | 驗收 |
|---|---|---|
| 1 | 在 CLI 預覽完整交易影響並作明確二次確認；CLI 不讀取私鑰 | R1–R7 |
| 2 | 安全地簽名、送出、確認，且在逾時／重送／未知結果下不重複扣款 | R8–R10 |
| 3 | 完成 Earn Vault withdraw 與非 delegated farm 的 stake／unstake／withdraw-unstaked | R1–R12 |
| 4 | P1：Liquidity withdraw-all 與 KLend reserve 即時 withdraw；P2：文件與可選主網模擬驗證 | 各自獨立驗收，不阻擋 P0 |

## 驗收條件

以下 R1–R12 為本計劃自成一組的候選驗收，不沿用 `20261217T1514Z-wallet-positions` 的 R1–R8；原有唯讀 R1–R8 仍須全部保持通過。

| 編號 | 前提與操作 | 判定方式 |
|---|---|---|
| R1 | 既有的 bind／view／unbind／query；另呼叫未支援的產品或網路操作 | 唯讀命令的輸出、JSON、規則與零簽名／零發送不變。未支援操作與非 mainnet-beta 在讀取 signer、模擬、簽名、送出前以固定錯誤拒絕，零網路寫入請求。 |
| R2 | 以 fake signer 與假金鑰目錄執行所有寫入命令；嘗試把私鑰、passphrase、keystore 路徑內容放進 CLI 參數、環境變數、binding store、設定或輸出 | CLI／Host binary 的相依樹與原始碼不含 OpenSSL 金鑰解析或私鑰型別；send 流程不接受私鑰、passphrase 或加密錢包路徑，只接受 signer 連線位置。binding 設定、JSON、文字、日誌、錯誤、行程列表均無私鑰或 passphrase；違規測試須失敗。 |
| R3 | 對每次交易生成 preview，包含錢包、網路、操作、目標、資產 mint、數量、接收帳戶、estimate／bounds、租金、費用上限、建立帳戶、cooldown／風險提示；之後分別改目標、改 mint、改數量、改 signer、改收款人、加未知 instruction、過期確認、取消確認 | preview 呈現全部必要欄位，未知估值不可顯示為 0。確認綁定不可變意圖、政策版本與界限；任何越界變動使確認失效並要求重新確認。取消、無 TTY 且未提供正確確認 digest、過期確認均不簽名、不送出。文字與 JSON 的語意一致。 |
| R4 | 測試 0、1、最大 u64、超過餘額、缺小數、不同 mint decimals、同名不同 mint、u64/u128 轉換、WAD 與 base units | 所有數量同時保留精確 base-unit 整數與人類十進位；不使用浮點數。stake 用 base-unit u64，unstake 用 WAD-scaled u128；轉換溢位、截斷或非整數餘額拒絕。未知 quote 不可當 0。 |
| R5 | 對每個支援操作以固定帳戶資料建立交易計劃，並拆解／驗證交易 | 驗證 program id、instruction discriminator、帳戶順序、signer／writable 旗標、金額、ATA、PDA、refresh 與 unstake 前置指令。拒絕未知程式、額外指令、錯誤 owner／mint、缺失帳戶。交易大小不超過 Solana 限制（v0＋ALT，1,232 bytes），必要時使用已驗證的 LUT 或拆出必要前置交易；不確定就不簽。交易序列化與反序列化有固定向量。 |
| R6 | 以 scripted RPC 對建好的未簽交易執行模擬，涵蓋成功、log error、execution error、帳戶不存在、租金不足、blockhash 過期、quote 超出界限 | 簽名前必定模擬；任一失敗即回報固定原因、不簽名、不送出。模擬結果與 preview 的差異（compute units、費用、租金、賬戶變更）在界限內可沿用確認，超出界限要求重新確認。 |
| R7 | 以 fake signer 與真實的隔離 signer 測試程式檢查簽名呼叫 | signer 只收到待簽的完整訊息 bytes（及必要長度／digest），只回傳 Ed25519 簽名與 signer 公鑰；Host 驗證簽名對應費付人公鑰且公鑰等於確認錢包。每次簽名請求只簽一次；digest 不符、簽名驗證失敗、signer 公鑰不符均不送出。 |
| R8 | 送出後模擬 accepted、processed、confirmed、finalized、duplicate／already processed、timeout、connection reset、429、dropped、blockhash expired、RPC 回傳不明 | 簽名後交易 bytes 凍結；重試只重送同一份已簽 bytes，並先查 signature status；不得重簽或重建後自動重送。鏈上確認才有 confirmed；不明或逾時且未證實失敗報 unknown／unconfirmed，提供簽名與下一步。新的嘗試須有新的明確確認，絕不誤報成功。 |
| R9 | Farm stake 建立新 UserState、既有 UserState、unstake、cooldown 未到與已到之 withdraw-unstaked；Earn vault 份額在 delegated farm 的情境 | 前置帳戶建立、租金、refresh、unstake 指令都在 preview 與模擬中出現。cooldown 來自鏈上狀態並顯示可提領時間；冷卻前不把提領當成可成功，也不以 sleep 等待。同一操作不因重試而重複質押或重複提款。 |
| R10 | 全部預設測試與 CI；另檢查 opt-in 主網流程 | 預設測試全程離線，所有 RPC、交易、時間、signer 以 scripted double／fake／可注入時鐘提供；無真網路、真金私鑰、真實 passphrase、OS keychain 存取。測試用金鑰與 passphrase 只可在測試進行時於暫存目錄動態產生，絕不進入版本庫或 fixture。主網只允許 opt-in、`#[ignore]` 的模擬（不簽名、不送出）；真實寫入是手動操作，不是 CI 或發布門檻。 |
| R11 | 五層依賴與狀態機窮舉測試；既有唯讀測試 | 元件不命名任何插件；插件互不依賴，只讀資料及 task-contract；Host 只透過任務狀態機傳值與啟動，不直接呼叫純函數；計時、重試、退避在 Host 狀態機外；沒有寫入 journal 或第二份設定真相。binding store 完全不改；所有唯讀測試與契約保持通過。 |
| R12 | 每個終態與失敗路徑輸出文字及 JSON；檢查欄位與退出碼 | Write Report 包含 schema version、命令、操作、錢包、網路、目標、精確數量與單位、簽名（若已簽）、狀態、slot／時間、費用、警示、固定錯誤碼與下一步；文字與 JSON 同義。任何路徑都不回顯敏感輸入、私鑰或 passphrase；失敗不 panic；未證實不宣稱完成。 |

## 限制與驗證

- **本輪只交付架構文件**。上述 R1–R12 是未來實作與驗收依據；本 PR 不含可執行交易功能、不改版本號、不改 main。
- **不把主網寫入當測試**：真實鏈上狀態、RPC 延遲、KTX 行為與價格波動只作上線後觀察；預設驗收以固定帳戶資料、錄製回應、交易雜湊向量與手動 opt-in 模擬證明。任何真實主網寫入須由使用者手動提供 signer 並明確確認，不在 CI、不交給背景 worker 自動執行。
- **OpenSSL 邊界**：OpenSSL 金鑰庫格式、解密與簽名只在使用者控制的 signer process 內發生；CLI／Host 的「不讀金鑰」以相依樹、符號／原始碼掃描、程序邊界與選配系統呼叫檢查證明。若探測到 OpenSSL 版本／演算法不支援、金鑰權限不正確或 signer 不可用，一律 fail closed，不退回明文金鑰或環境變數。
- **未決策不代定**：產品範圍、signer 部署形態、passphrase 每次輸入或快取解鎖、是否及何時支援硬體錢包，列於下方待董事長決定，本文件不替董事長選擇。

## 待董事長決定的範圍與安全問題

1. **首版支援範圍**：
   - 選項 A（建議）：P0 先做 Earn Vault withdraw（含全數／部分份額）及非 delegated farm 的 stake／unstake／withdraw-unstaked；Liquidity withdraw-all 與 KLend reserve 即時 withdraw 放 P1。成本較低、先建立可證明的簽名與交易安全邊界。
   - 選項 B：把 Liquidity withdraw-all 與 KLend reserve 即時 withdraw 一併放進首版。需要額外帳戶解析、LUT／compute budget 與 KLend 程式接口，PR 數與主網驗證成本上升。
   - 選項 C：首版只做 Earn Vault withdraw 與 farm stake，暫不含 unstake／withdraw-unstaked。範圍最小，但使用者無法在同一工具內安全退出 farm。
2. **Signer 邊界形態**：
   - 選項 A（建議）：CLI／Host 只連獨立本地 signer process（Unix domain socket）；signer process 擁有 OpenSSL 金鑰與 passphrase 流程；CLI binary 不連結 OpenSSL／金鑰解析。程序隔離與可測試性最強，需管理 signer 啟動與 socket 權限。
   - 選項 B：in-process signer 插件（同一 CLI 行程內）。使用較方便，但私鑰在同一行程記憶體，無法從 OS 層證明 CLI 行程未接觸金鑰。
   - 選項 C：每次由 CLI 啟動 `openssl` 子程序簽名。私鑰只在子程序解密，但 CLI 必須持有金鑰路徑並可能處理 passphrase，行程列舉與暫存／繼承 fd 風險較高，較難證明 CLI 不接觸金鑰。
3. **Passphrase 提供與解鎖政策**：
   - 選項 A（建議）：每次簽名前由 signer process 直接從 TTY／專用 fd／askpass 要求輸入 passphrase，不經 CLI、不落盤、不快取；最安全，但每次交易要人工輸入，非互動環境不可用。
   - 選項 B：本地 signer agent 解鎖一次後在記憶體快取 passphrase 或已解鎖金鑰，具 idle timeout／lock／停止時零化；方便連續操作，但記憶體暴露時間延長，需額外鎖定與審計。
   - 選項 C：使用外部憑證／硬體錢包（如 Ledger/Trezor）或系統級 secret service 作簽名器；安全性較高但超出本次 OpenSSL 金鑰庫範圍，需另設 plugin。
4. **硬體錢包**：是否由 P0 起即保留同一 signer protocol 的 hardware provider 介面（僅設計接口、不實作），或完全列之後版本？建議先保留協議的 provider 欄位與錯誤碼，不實作。

## 待補證據（批准前或實作 T1 前核對）

- KTX `/ktx/kvault/withdraw` 的 `amount` 欄位到底是 shares 還是 underlying token 數量（文件同時寫 decimal amount 與 U64::MAX 全部，SDK `withdrawIxs` 則明寫 shares）；須以真實錄製／模擬 fixture 確認，未確認前本地 instruction builder 為準。
- KLend `/ktx/klend/withdraw` 是否處理提款佇列、obligation collateral 或只做 reserve cToken redemption；P1 實作前以官方回覆與 fixture 核實。
- KTX 回傳交易中的 LUT、費付人、指令集合與版本；任何 KTX 路徑都必須在本機解碼並對照 canonical plan，不能簽 opaque base64。
- OpenSSL 版本矩陣與 PKCS#8 參數（AES-256-CBC／PBKDF2-HMAC-SHA256／scrypt）在目標 macOS／Linux 部署環境的可用性。
