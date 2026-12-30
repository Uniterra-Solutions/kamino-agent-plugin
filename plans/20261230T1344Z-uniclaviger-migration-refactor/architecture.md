# uniclaviger 全面搬遷與重構｜宏觀架構方案

## 基準、需求理解與範圍

- 董事長原話：「按照新的architecture methodology, 就 uniclaviger這個專案提出完整的搬遷、重構意見，使其符合我們最佳實踐之中的粉本設計」。2026-12-30 董事長批准原稿並指示「批准，開始切任務實作」。
- 基準：/Users/tszkinlai/uniclaviger main `fe5e591a2e74733804c176c18af0098f8fe04e3c`（架構核對時無未提交或未追蹤變動）；方法論依据 architecture-design-methodology 2.7.0（圖書館粉本 worked example、術語、四元五層、essential/accidental、五層專章、testing、principles、authority）與 refactoring-methodology 1.0.0。
- 範圍：整個 uniclaviger 專案——綁定、持倉歸併與補值、四個倉位動作、九個橋命令、簽名與控制服務、兩代 wire、檔案與歷史讀取、CLI 與報表、七份 contracts、十二項 Skills、發佈清單與工具、知識庫。保留線為實際 CLI、wire、schema、行為斷言；每次只搬一個決策，當片刪舊，逐片驗收。
- 原稿由架構設計司 2026-12-30 只讀提交（item 478），主任按 architecture-templates.md 收件清單逐項核對後定稿入本檔。

## 四元

### 2.1 Objects

範圍識別、網路、公開地址、綁定版本與寫入時間，請求識別、讀取目標、頁游標、區塊位置、帳戶內容或缺席證據、資產與單位、觀察值及來源，交易參數、付款人、收款帳戶、限額、費用樣本、模擬前後值、訊息摘要與簽名、交易識別，轉移識別、來源事件與證明、已觀察入帳資料，版本、指標、歷史摘要和發生時間。流程階段、可執行性、完整度與下一步均不在此列。

### 2.2 Atomic operations

以下是目標的公開操作全集，以表格壓縮重複欄位。每個操作名各自展開一台機器，同列共用記法，不共用實例或實體生命週期。名稱為提案，現有同義入口就地收斂。別名、值的建構細節、同機事件和存取器不另開門。

- 純操作以「—」表示無 permit。Requested 收 Start(input) 後按私有純判斷到 Succeeded(value)、Refused(reason) 或 Failed(kind)。無合法失敗的全函數只列成功，錯序仍拒絕。
- 有效果的操作從 Requested 收 Start，按表中順序發 X permit 並進入 AwaitingX，僅接受對應的 XReturned(value) 或 XFailed(kind)，回到下一個列明的等待點或結束。括號表示條件路徑。結果欄斜線前為成功或部分答案，後為具名拒絕、失敗或歧義。所有讀取另辨 Unavailable、TimedOut、Malformed，寫入另辨 Conflict、Denied、PossiblyApplied，簽送另辨 Rejected、PossiblySent。對不適用的分支不生成狀態。遲到、錯序、重複不得再發效果，按原契約忽略異請求或報 ProtocolViolation。這是表格記法，不實作為共用枚舉。
- 每列 owner 定義局部狀態，最後一欄的純判斷只在該功能內可見。Host 獨持操作實例，向機器送事件並提交效果。以下 C 為 component，P 為 plugin。命令與 actor 的對應見 2.3。

|Owner 與操作|Permit 順序|Typed outcome／失敗|私有純判斷|
|---|---|---|---|
|C wallet-binding · ValidateAddress|—|Address／InvalidAddress、SensitiveInput|候選值與可接受公開地址|
|同 · Bind|Input→Validate→Read→(Confirm)→(Commit)→(Reread)|Bound、Unchanged、Declined／InvalidInput、StaleRevision、WriteFailed|同址、換址同意、條件提案及重讀結果|
|同 · View|Read|Found、Unbound／SettingUnreadable|範圍與可顯示事實|
|同 · Unbind|Read→(Commit)→(Reread)|Cleared、Unbound／Conflict、WriteFailed|只清目前範圍|
|同 · ResolveWallet|有明示值時 —，否則 Read|Selected／Unbound、SettingUnreadable|指定值優先，不反寫|
|C positions-query · FreezeTarget|—|Target／Unbound、SettingError|固定 wallet、scope、revision、request|
|同 · QueryPositions|BaseSections→AccountEvidence→(Supplement)→Reconcile→Seal|Complete、Partial、Error、Cancelled／NoUsableFacts|相關性、缺欄及計價分組、忽略陳舊答覆|
|C position-reconcile · ReconcilePositions|—|Attributed、WithConflicts／TargetMismatch、Unmappable|歸屬、同帳戶跨來源身分、去重、衝突、欄位適用性|
|C positions-query · SealReport|—|Complete、Partial、Error／InvalidEvidence|覆蓋、空集合證據、缺口與穩定排序|
|C write-transaction · DepositCollateral|Snapshot→Plan→CheckEffects|DepositIntent／InsufficientAmount、InvalidTarget|入金單位、允許無既有倉位的條件、增量|
|同 · WithdrawCollateral|Snapshot→Plan→CheckEffects|WithdrawalIntent／InsufficientCollateral、LimitExceeded|指定量或全部、回收下限|
|同 · Repay|Snapshot→Plan→CheckEffects|RepaymentIntent／NoDebt、DebitExceeded|固定最大扣款、還款結果|
|同 · Borrow|Snapshot→Plan→CheckEffects|BorrowIntent／MissingPosition、RiskExceeded|已有抵押、新借款標的、淨收額|
|同 · AssessPlan|—|ExecutionEligible、SimulationOnly／UnsupportedConfiguration、FeeExceeded、RentExceeded|准入、用途上限、使用者界限與審核範圍|
|同 · PreviewPosition|Compile→Measure→Simulate→(BindDigest)→(CreatePreview)|Simulated、SimulationOnly、PreviewUnavailable／SimulationFailed、InvalidReceipt|前後事實、授權綁定內容、能否交出 digest|
|同 · ExecutePosition|LoadOriginal→VerifyBinding→Replan→Resimulate→Identity→Claim→Sign→Verify→Freeze→Height→Submit→Observe|Confirmed、NeedsPreview、Unknown／ExecutionDisabled、Expired、PreviewConsumed、IdentityMismatch、InvalidSignature、Rejected、ChainFailed|重綁原意圖、時窗、一次授權、簽後不可回退|
|C bridge-transfer · ListRoutes|—|Routes／UnsupportedRoute|產品放行的方向與資產|
|同 · QuoteTransfer|Terms→Costs|Quote、WithUnknownCosts／InvalidAmount、FeeExceeded、CapacityInsufficient|扣款上限、最低實收與費限|
|同 · PrepareTransfer|Recipient→Quote→(Allowance)|Ready、ApprovalNeeded、Gaps／MissingRecipient、InvalidQuote|前置條件及已知缺項，不能把未知當零|
|同 · DecideApproval|—|Skip、ExactAmount／UnsupportedSource、WrongSpender|是否足額與本次所需額|
|同 · Approve|Allowance→(StepPreview 或 StepExecution)|Skipped、StepResult／InvalidSpender、InvalidAmount|限來源授權、精確額度|
|同 · Burn|SourceEvidence→Recipient→(Allowance)→StepPreview 或 StepExecution|StepResult／ApprovalRequired、SourceUnknown、AlreadySubmitted|先決證據、不可重燒|
|同 · Receive|TransferEvidence→Proof→DestinationEvidence→(StepPreview 或 StepExecution)|Completed、PendingVerification、StepResult／InvalidProof、ExpiredProof、FeeExceeded|同筆證明、已消耗與入帳分開|
|同 · PreviewStep|BindDigest→Simulate→(CreatePreview→MovePointer)|Simulated、NeedsPreview／PreconditionFailed、SimulationFailed、StoreUnavailable|一步一份授權、替換資格、歷史約束|
|同 · ExecuteStep|LoadPreview→VerifyBinding→Revalidate（含按需前置身分及配置）→IdentityResult→Claim→SignExact→Verify→Freeze→Submit→Observe|Confirmed、Unknown、NeedsPreview／StalePointer、Expired、AlreadyClaimed、InvalidSignature、SubmitRejected、ChainFailed|步別、角色、摘要、確認時窗與證據一致性，特殊順序見 §6|
|同 · SelectMessage|—|Selected／NoCandidate、SelectionRequired、WrongMessage|零、一、多候選及指定值|
|同 · ResolveEvidence|—|Matched、PendingVerification、Conflicting／IdentityMismatch、InvalidAttestation|來源、訊息、資產、金額、收款與入帳關聯|
|同 · InspectTransfer|Lookup→(Source)→(Proof)→(Destination)|Progress、Partial、ManualIntervention／NotFound、AmbiguousSource|從觀察推導步驟、全程狀態與建議|
|同 · ResumeTransfer|Inspect|Restored、AwaitProof、ReceivePossible、Complete／ManualIntervention|已完成步集合與下一個合法操作|
|同 · RefreshProof|Lookup→(Proof)|Ready、Pending、Expired／RateLimited、InvalidProof|同一筆更新證明的資格，不給簽送權|
|C write-transaction 內獨立簽名授權功能 · MatchIdentity、AuthorizeSignature、AuthorizeEventUse|各 —|Matched、Permitted、PermittedOnce／SlotMismatch、WrongIdentity、WrongDigest、WrongPurpose、Consumed、Expired|請求身分、精確內容、一次用途。服務端與客戶端各驗自己的信任邊界|

四個倉位操作的 CheckEffects 是接收模擬證據的事件需求，由 Host 在 PreviewPosition 或 ExecutePosition 的相應節點交回，不能為此重做一次模擬。共用操作由 Host 接線，其他 component 不直接呼叫。下表逐項列出適配操作，具體供應商名只出現在 owner 與其內部實作說明。

|P owner 與操作（各自成機）|Permit|答案／失敗|私有純判斷|
|---|---|---|---|
|terminal · ParseRoot、ParsePosition、ParseBridge、ShowHelp、ShowVersion|—|Command、Help、Version／Syntax、InvalidCombination|原 argv 掃描、別名、參數與字串格式|
|terminal · ReadAddress、ConfirmRebind、WriteOutput|ReadInput、ReadAnswer、WriteStream 各一次|Candidate、Yes、No、Written／Cancelled、InvalidInput、OutputFailed|輸入、提示與輸出錯誤|
|terminal · ProjectQuery、ProjectPosition、ProjectBridge|—|Document 含 exit 與輸出目的地／UnsafeOutput、InvalidReport|文字、JSON、錯誤碼、缺值與有界脫敏|
|store · ReadBinding、CommitBinding|Read、LockedCompareWrite|Binding、Absent、Committed／Corrupt、RevisionConflict、Insecure|檔名、版本、鎖內比較與原子替換|
|store · LoadTransfer、FindSource、CommitTransfer、CleanHistoricalRecord|LockedRead、Lookup、LockedCompareWrite、LockedRewrite|Loaded、Found、Stored、Cleaned／Missing、Ambiguous、BadVersion、Conflict、CleanupUnavailable|歷史解析、按步交易識別索引、版本不變清理|
|store · CreatePositionPreview、LoadPositionPreview、ClaimPositionPreview、RecordPositionSignature、ClosePositionPreview|Create、Read、CompareClaim、CompareAppend、CompareClose|Created、Loaded、Claimed、Recorded、Closed／Exists、Missing、ExpiredAtClaim、RevisionConflict、IllegalTransition|鎖內條件、不可改欄位、簽名一致性|
|store · CreateStepPreview、LoadStepPreview、ClaimStepPreview、RecordStepSignature、CloseStepPreview、SupersedeStepPreview|同上述五項，另 CompareSupersede|同上及 Superseded／另有 PointerMismatch、NotReplaceable|獨立命名空間及版本條件，無權自行選下一步|
|portfolio · ReadSections|Get|Sections、Partial／BadShape、MissingSection|一次 GET 八區翻譯、來源缺口|
|metrics · ReadObligationPnl、ReadVaultPnl、ReadVaultMetrics、ReadLiquidityPnl、ReadStrategyMetrics|各 Get|Fields、NotProvided／WrongUnit、UnknownPeriod、BadShape|五端點欄位、計價與品質，表內查值留私有|
|rpc · ResolveEndpoint、CheckNetwork、ScanAccounts、ReadAccount、ReadBatch、ReadTransaction|— 或各一次 Exchange|Endpoint、Network、Page、Account、Batch、Transaction／InvalidEndpoint、WrongNetwork、RateLimited、Truncated、ContextTooOld|URL、封包、帳戶、cursor、context、錯誤分類|
|klend · CollectPositions、ReadSnapshot、DescribePrices|Scan→(Read)、Explore→FinalBatch、—|Evidence、Snapshot、PriceDemand／IncompleteScan、InconsistentBatch、UnsupportedConfiguration|佈局、單批需求與缺席證據、角色及餵價索引|
|klend · PlanDeposit、PlanWithdrawal、PlanRepayment、PlanBorrow|各 —|PlanWithEvidence／InvalidReserve、InsufficientLiquidity、UnsupportedConfiguration、ArithmeticFailure|協議捨入、初始化、風險數值、刷新與 Farm 指令及已核對配置事實|
|klend · DescribePostAccounts、ValidateSimulation|各 —|Demand、VerifiedDiff／MissingPostAccount、ReceiptMismatch|T24 與 Farm 回讀、stake 差額|
|scope · DecodePrices|—|PriceSamples／WrongOwner、InvalidLayout、UnsupportedIndex、Stale|指定批次 feed、spot、TWAP、時間證據|
|solana-tx · CompilePosition、AssemblePosition、DecodeMessage、DecodeTransaction、DecodeEncodedTransaction|各 —|Unsigned、VerifiedTransaction、Decoded／Oversize、InvalidLookup、WrongSignature、Malformed|v0、ALT、完整 envelope、本地驗證|
|tx-submit · ReadBlockhash、ReadHeight、ReadBalance、QuoteRent、QuoteFee、Simulate、SendFrozen、QuerySignature|各一次 Exchange|Blockhash、Height、Balance、Rent、Fee、Receipt、Accepted、Duplicate、Processed、Absent、Confirmed、Finalized、ChainFailed／ContextTooOld、ProgramRejected、PreflightRejected、SignatureMismatch、PossiblySent|上下文下限、租費數值、簽送回應與狀態分類，重送仍是同一個單次操作|
|cctp 協議功能 · ResolveProfile、ResolveAsset、CheckProtocolAmount、CalculateQuote、ResolveMode、BindMessage、VerifyProof|各 —|Profile、Asset、Amount、Terms、Mode、BoundMessage、Verified／WrongDomain、WrongAsset、BadMessage、InvalidProof、FastExpired|V2 常數、費率與 finality、事件模板及原始證明|
|cctp 內 Iris 適配 · ResolveEndpoint、ReadFees、ReadFastAllowance、ReadAttestation|— 或各 Get|Endpoint、Schedule、Allowance、Evidence、Pending、Expired／HttpError、NonJson、ShapeMismatch、TransportError、RateLimited|headers、HTTP、格式及原始候選，Host 再交協議機核對|
|evm · ResolveEndpoint、SelectProfile、ValidateAsset、ValidateSpender、BuildApproval、BuildBurn、BuildReceive、EncodeTransaction、DecodeTransaction、VerifyAndFreeze、ExtractDeposit、ExtractBurn、ExtractReceive|各 —|Endpoint、Profile、Asset、Spender、Call、Encoded、Decoded、Frozen、Event／WrongNetwork、WrongToken、ForbiddenCall、InvalidSignature、EventMismatch|兩個不可變網路配置、ABI、EIP-1559、簽名及收據事件|
|evm · VerifyNetwork、ReadNonce、ReadFeeQuote、EstimateGas、ReadAllowance、SubmitRaw、ReadReceipt|各 Exchange|Network、Nonce、Fee、Estimate、Allowance、Accepted、Receipt、NotFound／WrongChain、Reverted、RateLimited、Rejected、PossiblySent|chain id、gas headroom、receipt 與 RPC 錯誤|
|solana-cctp · ResolveRecipient、AssessFees、PlanBurn、PlanReceive、Compile、ParseMessage、ExtractSent、ExtractReceived、CheckEventAccount、VerifySignature、AssembleBurn、AssembleReceive、VerifyFrozen|各 —|Recipient、Costs、Plan、Message、Event、AccountEvidence、Verified、Frozen／MissingAccount、WrongMint、InsufficientRent、InvalidEnvelope、SignatureMismatch|ATA、程式及帳戶索引、legacy 訊息、雙簽順序及本地驗證|
|signer-client · PrepareRequest、DecodeRequest、EncodeReply、ValidateReply|各 —|BoundRequest、Request、Frame、Matched／BadVersion、BadFrame、BindingMismatch|sign wire 編解碼、關聯及回應綁定|
|signer-client · GetIdentityV1、GetIdentityV2、SignMessageV1、SignMessageV2、AllocateEvent、SignEvent、RetireEvent|各 SignSocketExchange|Identity、Signature、Allocation、Retired／Locked、MissingSlot、Denied、InvalidResponse、PossiblyApplied|v1 單槽、v2 指定槽與 event 欄位，無控制權|
|openssl-signer · Probe、Harden、InspectKey、UnlockPrimary、UnlockSecondary、GenerateEventKey、GenerateHandle、SignMessage、SignDigest、SignEvent、DestroyKey|各對應 ProviderCall|Capabilities、Hardened、Snapshot、OpaqueHandle、Signature、Destroyed／Unavailable、BadPermissions、WrongKey、UnlockFailed、ProviderDenied|OpenSSL 能力、PKCS#8、檔案、金鑰與資源清理|
|openssl-signer · DeriveAddress、VerifyMessage、VerifyDigest|各 —|Address、Verified／MalformedKey、BadSignature|公鑰地址與簽名驗證，密鑰永不作事件|

另有下列獨立變更原因，放在現有 crate 內，無跨 plugin 呼叫。

|Owner 與操作|Permit|答案／失敗|私有純判斷|
|---|---|---|---|
|P store crate 內靜態資源適配 · LoadVersions、LoadFieldCatalog、LoadDecimals、LoadSources、LoadSemantics|各 —|Versions、Fields、Decimals、Sources、Units／InvalidCatalog、VersionMismatch|原五份內嵌契約的格式與值，不讀外部可寫設定|
|P store crate 內獨立確認編碼功能 · EncodePositionBinding、VerifyPositionBinding、EncodeStepBinding、VerifyStepBinding、DeriveTransferId|各 —|CanonicalPayload、Matched、TransferId／BadEncoding、DigestMismatch|逐欄位編碼、domain、雜湊與既有識別算法。Host 以 BindDigest 或驗證需求驅動，磁碟機器不調用它|
|P signer 專用 control 適配（現有 openssl-signer/control）· DecodeControl、EncodeControl、RequestUnlock、RequestLock、RequestStatus|前二 —，後三各 ControlExchange|Command、Frame、Unlocked、Locked、Identity／WrongSlot、BadFrame、Denied、Disconnected|v1/v2 槽標記、控制封包與受保護輸入，無 sign 通道|

### 2.3 Tasks 與 Host flows

每個正式入口各一張表。箭頭是收到前一操作的有型別結果後，發出的下一個驅動許可。終態只有交付、拒絕、失敗、未決或取消中適用者。報告中的下一步只供顯示，不能自動執行。

|Host 入口|邏輯轉移、恢復與停止|
|---|---|
|CLI 啟動、help、version|取 argv→依原排序辨識 bridge、position、一般命令→語法與配置→唯一命令。Help、Version 直接輸出，Syntax 依原規則終止。成功或失敗均按已取得資源逆序清理|
|bind、view/show、unbind/clear|各驅動相應機器。換址拒絕即報告，條件寫失敗僅按原 Reread 許可重讀，不重放覆寫。view 沒有寫許可|
|query/positions|讀綁定→固定目標→按原序收主資料及帳戶證據→按缺欄補值→歸併→封存→輸出。異請求不納入，取消不交完整報告。可恢復讀取依原策略同端點重試，耗盡交缺口或錯誤，證據不足不能報空倉|
|deposit-collateral、withdraw-collateral、repay、borrow|各自選錢包及動作。預覽走讀取→計畫→編譯→估費租→模擬→核回讀→允許才存預覽。執行先取原件並驗證，再走重算，拒絕、需新預覽、只可模擬在相應節點停止。簽前重建僅限原有可達事件，簽後只能追蹤原簽名|
|PositionDelivery|Accepted、Duplicate 或不確定送達→查本地簽名。Processed→只查，Absent 且可重送→同 bytes 單發後再查，矛盾簽名不得重送。確認或最終確定且無鏈錯誤→Confirmed，鏈錯→Failed，明確送前拒絕→Rejected，查詢額度耗盡、查詢錯或未知→Unknown 保留簽名。保留正式序列中對重送回應的處理，不能把其拒絕誤作首次拒絕|
|routes、quote、prepare|分別為清單、條款與成本、完整前置核對。prepare 接收精確授權建議，僅回報缺項，沒有 approve 效果。precheck 是 Skill 名稱|
|approve、burn、receive|各只處理當步。Skip 直接結束，可模擬才產生當步預覽。執行按 §6。明確拒絕停止，已送待查只輪詢，可能送出或預算用盡保留交易識別，轉交後續查證，不套用倉位重送。任一步成功都不直接開下一筆寫入|
|status、resume、reattest|各從 transfer id 或來源鏈與交易識別進入→選候選→來源回執→證明→目的證據→按需記錄→報告。status 給進度，resume 還原已完成步及可辦事項，reattest 依現碼只查原筆 Iris。Pending 按原界限再查，限流、過期、未明交事實與下一步。無簽名、無重燒、無自動 receive|
|Signer serve、shutdown|ValidateConfig→Harden/Probe→受保護 sockets→Serve。依現行初始化次序逐項登記資源，接受時核 peer UID、通道、frame、版本，錯誤隔離。金鑰檔改變、idle、信號或退出觸發相應鎖定、撤銷、清理、稽核，失敗亦逆序釋放|
|Signer unlock、lock、status|各一台控制流程，v1 預設單槽，v2 明示槽。unlock 從 tty 或繼承 fd→控制請求→核檔及身分→安裝或拒絕，失敗達現行門檻由 runtime 發冷卻有效事件。lock 清該槽，status 只回公開身分與狀態，缺槽、未支援 provider 停止，無自動重試|
|Signer GetIdentityV1/V2、SignMessageV1/V2|每版每操作各機。身分查詢只交公開值，簽名依通道與請求驗證→槽可用及精確內容授權→一次 provider call→回應／稽核。拒絕或回覆斷線不自行重簽|
|Signer AllocateEvent、SignEvent、RetireEvent|分別核主槽與用途後配置、核 handle 與完整綁定後單次簽用、撤銷。已用、過期、錯轉移一律無新簽名。擦除與非敏感稽核依現有時序，event 不升格為常駐槽|

### 2.4 Actors

- CLI Host 是該命令的全局持有者，獨占本輪 permit、證據、寫入能力、原簽名及輸出。Signer Host 是獨立程序內唯一 actor，獨占槽、金鑰能力、event 表、控制通道及稽核。兩者只交換版本化公開請求與結果，不共享可寫記憶體。跨程序同一持久物件以原 lock 加 revision CAS 串行化。store 是執行 Host 指令的唯一磁碟出口，不能自行決定提交。
- 兩個程序各有唯一 runtime 入口。CLI 保留請求時間、原本倉位 run.now、橋步驟重新取時及原有單調處理，單一邏輯事件只取一次並傳給全部消費者。Signer 以服務的 monotonic elapsed 計時，跨程序不用兩種時基相減。鏈上 Clock、slot、height 是外部觀察。request id、nonce、序號與配置 handle 的請求歸 runtime，保留原格式與產生時點。密碼學熵由 Signer runtime 經受保護 provider 能力取得，私鑰、熵和解密內容絕不送入共享 data 或 CLI。
- 未見正式固定 N worker pool。維持 CLI 同步調度、Signer 現有事件迴圈和鎖粒度。測試執行緒不構成生產規格。並行 CLI 各有私有回合，只有勝出 CAS 者可繼續，任何 I/O 執行者只回具關聯的事件，不改全局狀態。不要新增排程器服務或併發策略。

## 層變更（只列有變更的層）

以下列邏輯單位。功能可在原 crate 內有獨立可見邊界，無須一個功能一個 crate。

|層與改動單位|存在功能|使用者|禁止事項|
|---|---|---|---|
|kernel/form|沿用 machine!、data! 與檢查器，補足顯式拒絕、同目標列舉及缺少的宣告形狀才擴充|所有宣告者|不含業務詞、實際狀態、政策、工具集合|
|data/shared|統一多方共用的值與已觀察事實|兩 Host 與各機器|無方法、政策、流程、SDK、wire 或寫入口|
|C wallet-binding|地址准入、範圍綁定與目標選擇|綁定、查詢與倉位 Host|不讀檔、不送交易|
|C positions-query|固定目標、補值需求、覆蓋與封報|查詢 Host|不識別具體服務、不重做歸併|
|C position-reconcile|身分、資料衝突、欄位歸屬|查詢 Host|不判整份報告完成、不發 HTTP|
|C write-transaction 倉位功能|四個意圖、風險與額度准入、預覽授權及一次執行|倉位 Host|不寫協議指令、不排程重送|
|C write-transaction 簽名授權功能|精確請求、用途和公開身分的一致性|兩 Host|不見私鑰、不開 socket、不讀槽內部|
|C bridge-transfer|轉移政策、逐步授權、證據歸併與續辦判斷|橋 Host|不見鏈 SDK、證明服務與輪詢進度|
|C task-contract 清退|逐項還原操作歸屬，最後撤銷目錄與 workspace 登記|現有使用者逐片改接 owner|不留下共用任務清單或替身|
|P portfolio、metrics|各處理自己服務的讀取與翻譯|查詢 Host|不判全局空倉、不互相補查|
|P rpc、tx-submit|前者讀鏈事實，後者單次估價、模擬、送出與追蹤|查詢、倉位、橋 Host 依操作使用|不隱藏重試、不改端點、不相互呼叫|
|P klend、scope|前者負責協議帳戶、計畫和回讀，後者只解指定價格|查詢及倉位 Host、倉位 Host|不互調、不決定產品放行名單|
|P solana-tx|倉位交易編解碼及驗簽|倉位 Host|不把橋指令混進既有允許集合|
|P cctp 的協議與 Iris 功能|分別核對訊息與讀取外部證明|橋 Host|互不直接驅動，不決定重燒或等待|
|P evm、solana-cctp|各自組交易、核事件、驗簽與凍結|橋 Host|不互調，不推斷全程完成|
|P store、靜態資源與確認編碼功能|分別負責條件持久化、靜態資料與固定格式編解碼|CLI Host|無自主寫入、無第二份授權政策|
|P terminal|CLI 文法、顯示與安全輸出|CLI Host|不判可否執行、不碰金鑰|
|P signer-client|sign 通道客戶端與共用 sign frame 編解碼|CLI、Signer Host 的 sign 端|無 control、解密或暗重簽|
|P openssl-signer 與 control 適配|受保護金鑰機制、控制封包|僅 Signer Host|不連 CLI、不決定交易授權|
|Host cli runtime、binding/query、position、bridge flows|各管裝配與資源、綁定和查詢、倉位送達、跨步查證|uniclaviger|不解析協議欄位判成功、不直接呼叫私函數|
|Host signer runtime、slot、event flows|服務與資源、槽生命週期、一次能力與稽核|uniclaviger-signer|不依賴 CLI、不授予廣播權|

## Essential／accidental 與政策 owner

判準為替換實作後，產品仍須保證哪一個答案。既有外部協議必須保留，把其機制放進 plugin 沒有授權換掉它。

|決策與理由|唯一政策 owner|可替換細節及其 owner|
|---|---|---|
|換址須同意、指定錢包不改綁定，不因儲存方式而異|wallet-binding|提示語與輸入 terminal，檔案與 CAS store|
|歸屬與衝突不能因來源增減而變，完整報表另須覆蓋證據|position-reconcile 管同一筆，positions-query 管缺口與整份結論|portfolio、metrics、klend 各解自己的來源|
|金額意圖、可否建倉、扣款上限、風險准入、審核範圍不隨 SDK 改變|write-transaction|klend 解配置與計算實際量，scope 提供價格證據，solana-tx 核封包。具體市場識別由接線傳入穩定值，放行集合與判準只有一處，不能由設定檔改寫|
|方向、原生資產、精確授權、不能多燒、證據同筆是產品承諾|bridge-transfer|cctp 提供協議事實，evm 與 solana-cctp 各驗本鏈，沒有第二份業務路由表|
|摘要涵蓋哪些意圖及多久有效是授權政策|各自的倉位或橋授權機|固定欄序及雜湊屬對應編碼功能，store 只執行附條件提交，鎖內核對所給期限與版本|
|簽名必須綁用途、身份和內容|簽名授權功能|wire 由 signer-client，金鑰機制由 openssl-signer，槽存活與撤銷歸 Signer Host|
|失敗可否重試依賴全局是否已送及現有預算|各 Host flow 表|各 plugin 只辨認觀察結果，runtime 管時距與數量，retryable、nextAction 只作既有輸出投影|

依賴方向固定為 Host 驅動 C 或 P，各自只讀 kernel 及中立 facts。C 的型別、變體、事件、permit 不出現 Portfolio、KLend、Scope、Iris、CCTP、EVM、Solana、JSON 等具體實作詞。不同網路若共用既有同一套 EVM 行為，以不可變 profile 表達，不為兩個參數值複製機器。變更一個 provider 的解析只動其適配與接線，不改政策。

## 新 facts 與共享 types 歸屬

只把下列已由多方使用的事實從混合型別拆出，能沿用舊值就沿用。均為記憶體邊界，無新增磁碟欄位。

|data 中立事實|唯讀來源與讀者|唯一寫入者|
|---|---|---|
|ScopeId、Address、Revision、綁定地址或清除時間|原設定與輸入→綁定、查詢、倉位|CLI Host 經條件提交|
|RequestId、Timestamp、Slot、目標版本、來源定位、原始精確值及單位|runtime、帳戶和服務回應→查詢與歸併|CLI Host|
|帳戶要求及原始批次、明示缺席、slot 下限、鏈上時間、價格樣本、模擬前後量|讀取與解碼結果→計畫與回讀|CLI Host|
|意圖輸入值、費限、實測費租、公開簽名、訊息摘要、發行及到期時間、簽署或提交時間|命令與經驗證結果→授權、追蹤及持久化|CLI Host|
|轉移識別、步別、來源與目的帳戶、交易識別、原始及經證明的訊息識別、觀察時間、指標與歷史版本|事件、回執、舊紀錄→查證及續辦|CLI Host，分開 record 與 preview 權限|
|公開身分、用途、請求內容摘要、公開能力識別與到期時間|Signer 已核實回應→各自的授權機|Signer Host 產生服務端事實，CLI 只記收到的公開結果，無共享可寫槽|

- BindingState、Completeness、PositionPlanUsage、PositionStatus、PreviewState、BridgeStepState、BridgeTransferStatus、BridgeNextStep、SignerState、失敗與報告均歸相應機器答案或私有投影。不能把狀態改名為「事實」留在 data。舊檔若只記狀態，store 私有 DTO 原樣解出舊語意，由 Host 送還相應操作作恢復事件，不虛構時間、簽名或入帳證據。寫回維持原 schema。wire DTO、catalog 解析、序列化與業務建構移出 shared。
- 單輪計畫、權限、錯誤、候選及驗證後輸入留在 owner。Host 僅保留必要的回合關聯、資源及未完成效果。完整已簽 bytes 只留當輪受限記憶體。槽與一次能力是私有權威狀態，不能作可重建快取。catalog 索引及來源索引可從唯讀版本檔或持久記錄重建，不得凌駕原資料。

## 契約與流程邊界

### 6.1 一次效果的交接

操作交出中立 permit，Host 依當前 flow 與能力派送，plugin 機器經 runtime 做一次 I/O，回傳 typed outcome，接線只對應具名事件，原機器按表前進。每一項結果由 Rust 窮盡 match，不准看 error.message、布林組合或回讀下層 stage 補判。以 Claim 為例，AwaitingClaim 收 Claimed(revision) 才可前進，收 StaleRevision、AlreadyUsed、WindowElapsed 或 WriteUncertain 各入相應無簽名分支。沒有第二個「應該可以簽」入口。

|下層觀察|Host 的邏輯決策|runtime 邊界|
|---|---|---|
|已有重試語意的讀取發生限流、暫時不可用、逾時|按該讀取表 RetrySame 或交付缺口，不替所有 GET 新增 retry|端點、退避、次數、期限沿用各路原值，回報 BudgetAvailable 或 Exhausted|
|缺設定、錯鏈、無權限、格式錯、證據不一致|拒絕相應效果，查詢按原規則保留部分資料|無端點切換、無偷偷重試|
|預覽不可寫、CAS 衝突、寫入不明|保留既有警告或失敗，沒有成功 claim 不簽。查詢的 best-effort 寫失敗不冒稱已提交|維持原 lock、CAS、清理次序，無第二 writer|
|簽名錯誤、已知拒收、可能已送、已確認後回應中斷|分別零廣播、拒絕、查原識別、保留已證事實。橋查證與倉位重送分表|時間、輪詢與剩餘次數不進 machine state set|

### 6.2 Canonical 次序與外部不回歸

1. 原命令別名、help/version、flag 組合、空白、錯誤先後、環境與預設優先次序不變。保留 bridge 先於 position 的辨識。讀取主網限制與拒絕時零外連不變。各網路 flag > env > 內建值，橋首個非空非法值即拒，禁止 EVM/Iris 借 Solana endpoint。signer socket 明示值照舊檢查，僅 execute 讀環境、接 sign 通道。CLI 不依賴 OpenSSL、Signer Host 或 control。
2. 查詢固定原 scope、request、wallet 與版本，Portfolio 八區和帳戶掃描先於補欄。保留原鍵、欄位、單位、來源、證據時間、slot、衝突、排序與頁面次序。相同觀察合併佐證，負值、未知期間、缺值、未證明空集合各有原語意。catalog 與 fixtures 不是第二份政策。
3. 倉位保留 mainnet-beta、四個動作的單位、十進位 1..18446744073709551614、只提款有 --all、僅存入可按原條件建 Vanilla、借款要已有抵押。探索後以同一最終 B 批次及其 Clock 為準，保留 minContextSlot、舊價拒絕、單段 spot/TWAP、Btu8835 市場及 5rvXFUUZ 儲備、3t4JZcue feed、index 13 等完整既有條件，不能只比前綴。允許集合外的 Scope、stale、Farm 依現碼區分只模擬及拒絕，既有 delegated collateral Farm 同步及回讀，不新增 Init、獨立 Farm 或債務 Farm 放行。維持 5,000 lamports 費限、10,000,000 租限、1,232 bytes 及單交易限制。
4. 預設與 --simulate-only 行為一致。可執行的成功倉位模擬會嘗試存預覽，SimulationOnly 不存、不交 digest，儲存失敗按原 PreviewUnavailable。二者均不簽送查狀態。不能照根索引一句「never write preview」覆蓋正式分支。--execute 與 --confirm-digest 缺一不可，禁止 TTY、--yes、舊確認繞過。倉位原件→重讀重算重模擬→身分→claim→一次 sign→本地驗證→記 Signed 再 Frozen→核高度→廣播→追蹤。正式追蹤預設最多三次查詢，最多兩次額外同 bytes 送出，依原設定可縮小。簽前最多兩次重建的元件事件不能因此新增正式重建路徑。
5. 橋維持 Ethereum Mainnet、Arbitrum One 各與 Solana mainnet-beta 雙向共四路 native USDC，0 < amount ≤ 10,000,000、最多六位小數、fee bound < amount，預設 Standard、明示 Fast。approve 僅 EVM 來源，足額跳過，不足只准審核 spender 當次額，無無限授權。收款 ATA 須已存在。各步模擬獨立、不能串授權。依舊顯示估值、未知及可能殘餘費租。
6. 倉位 kamino-write-confirmation/v2 與橋 uniclaviger-bridge-confirmation/v1 分開。保持原 domain、欄位及陣列順序、長度與數字編碼、可選值標記、nonce、時間、摘要大小寫及既有測試向量。橋綁定步、轉移與來源請求、路線、簽名角色、付款與收款、金額、模式、費限與相關訊息。兩者執行授權 TTL 300,000 ms，保留各入口原取時與倒退處理，邊界 now ≥ expiresAt 不授新權。position-previews/v2、bridge-previews/v1、bridge-transfers/v1 不改名、不轉檔。
7. 橋先建不可變預覽內容→CAS 更新 record 當前指標與歷史→舊件標 superseded，失敗走原補償。不可把兩檔寫入推定為單一原子操作。執行核當前指標及版本→重驗，Solana 來源 burn 例外先驗主槽並配置 event，再用實際公鑰重模擬，配置不等於簽名。領取先核原證明。claim 預覽→記錄 CAS→按用途簽一次（Solana burn 主槽及 event 各一次）→本地驗證→持久化簽名進度與凍結→一次廣播→按回應記帳。任何不確定送達不重燒、不重簽。預覽過期不抹除歷史查證權。
8. 查證保留 approve.tx、burn.tx、舊 burnTx 回讀優先序及多候選顯式 --message-id。只有模板與原筆事實相符才採用 canonical attestedMessageId，保留原頂層識別。status、resume、reattest、兩種查找與 receive 共用同一答案。已消耗未證入帳待核，第三方已完成不重送。Iris 預設等待上限 300,000 ms、間隔 5 s，步驟狀態預設 3 次、間隔 500 ms，各自獨立於授權 TTL。沿用 Iris GET headers、HTTP/HTML/shape/transport 分類及有界 diagnostics。
9. Signer 保留 v1 單 Solana、v2 solana_ed25519 和 evm_ecdsa 獨立鎖、預設 idle 300 s、失敗冷卻 5 次／30 s、檔案變動及信號鎖定。目錄 0700、檔與 socket 0600、owner、非 symlink、peer UID、受限 frame、mlock、zeroize、hardware 拒絕不變。event 只限該筆 Solana burn，300,000 ms，使用、撤銷、到期或服務結束按原規則清除。未知送達不當成明確失敗處理。稽核、報表、持久檔不留秘密或完整已簽交易。
10. 保留 cli-output/v1、tx-output/v2、bridge-output/v1，文字與 JSON 同源，精確數值、null 與原因、固定 error、additive diagnostics、stepResult 與 transferStatus 分列及 submitted 三態。逐命令照原 exit 表，成功或允許的部分結果 0，業務失敗或提交未知 1，語法錯誤 2 且 stderr-only。Signer 另守其原格式。十二個 Skill、安裝入口、清單、輔助腳本與既有停止點不變。

## 替代方案、風險與不做事項

|方案|取捨|
|---|---|
|維持 task-contract 再擴充描述符|短期少改 import，但每加一個操作都要維護第二份簽名與權限表，無法消除繞路|
|用一台交易機統管倉位、橋和 signer|倉位可有限同 bytes 重送、橋未知只查、event 僅單次。合併會引入跨用途非法轉移|
|全量重新命名、雙跑新舊決策再切換|易比較輸出，卻保留第二真相並增加不可逆效果風險。按決策逐片替換|
|改 schema 以消除歷史狀態|資料會較直接，代價為遷檔和恢復風險。保留邊界 DTO 和唯一歷史解析器|
|用全量 E2E 或新增契約套件證明搬遷|會把服務可用性與舊實作偶然結果混進 oracle。保留原業務測試與局部可判定證據|

不增加鏈、資產、任意呼叫、代付、自動建 ATA、重領租金、自動撤銷、背景簽送、重送政策或新 wire。不中途修正既有行為差異。跨檔當機窗口、主網實際簽送與到帳、公共服務可用性、無限事件序列均未證。不得用 fixture 宣稱服務端已履約。

## 現狀與逐步搬遷清退（切片順序）

路徑記法為 K=crates/kernel/form，D=crates/data/shared，C/x=crates/components/x，P/x=crates/plugins/x，H=crates/host/cli，S=crates/host/signer。源檔相對各自 src/，h/ 表示 H/src/host/，測試相對所指 crate 的 tests/，表內省略 .rs，花括號逐一展開。下列是順序清單。每行以一個決策為界，標有「逐項」者每個所列操作各交一片，前片通過才開下一片。

**每片共同門檻**　先找到正式入口、相鄰消費者、原測試與原外部效果。該決策的 owner、caller、測試、文件和 maps 一起移，刪舊判斷、pub use 舊名、delegate、預設 fallback、別名、雙寫與失去最後責任的 module／Cargo 邊。不能先蓋空殼，也不能保留兩個入口等最後清掃。未搬的獨立責任留原位。屬於該操作的 shared 欄位和 task-contract descriptor 同片撤走，原權限改由實際效果入口唯一持有，不能先複製。每片只准改測試的 import、路徑、fixture 接線或操作驅動，原期望值、次數、次序、失敗種類、零效果斷言逐條保留。未取得等強證據的片不得併入。

|片／現況與源檔|唯一落點及同片刪除|既有 oracle 與可觀察結果|
|---|---|---|
|01 K/lib，C/task-contract/contracts 內核例|沿用表單。現有 open 會略過缺格檢查，若缺顯式拒絕表達才擴 form。各 owner 遷移時逐表關閉 open，保留原非法事件結果，不造自循環吞錯|K/form、doctest、C/task-contract/contracts 核例。漏格、不可達、重複格、未定型拒絕，不同事件同目標可列出，不誤判合法匯合|
|02 H/{main,position_cli,bridge_cli,signer_socket}，P/terminal/{input,position_input,bridge_input,lib}|逐項收斂命令辨識、解析及 signer flag，terminal 管文法，Host 只供參數。刪重抄 token、option_takes_value 及無用 _outcome_alias、_error_anchor 等錨點|H/{legacy_write_lock,position_cli,bridge_cli,position_modes,bridge_compatibility}，terminal/{position_cli,bridge_cli}。保 help、錯誤先後、非法參數零 signer/RPC|
|03 H/main、h/{mod,endpoint,http,rpc}、bridge_cli，P/evm/endpoint、P/cctp/iris、P/rpc/position_read|逐入口搬唯一 endpoint 選擇至 runtime，格式驗證歸各適配。刪重複選源及 transport 業務分支。再逐讀取將 is_retryable、retry_evm、retry_solana 的業務選擇移到 Host 表，刪 plugin retryable 決策|H/{position_endpoint,bridge_endpoint,acceptance}、h/rpc 內測、P/evm/evm_endpoint。空白、錯鏈、429、同端點與退避序列|
|04 H/{main,position_cli,bridge_cli}、h/{mod,position,bridge,bridge_write}、S/server、engine|各程序逐項集中 now、request id、nonce、handle 申請。刪分散 NEXT 及直接拼接，不改產生時點或字節。檔案暫名序號只作同鎖內資源識別|H/{wiring,position_flow,bridge_flow,bridge_fault}、H/tests/{position_support,bridge_support}/clock、S/{engine,event_account}。同輪一致、到期與回撥|
|05 C/wallet-binding/{address,binding,binding_task,results,lib}、D/{shapes,contracts}、h/{mod,machine,position_io,position}|逐項 Validate、Bind、View、Unbind、ResolveWallet。拆共用 request 分支，刪 Host 二判、讀寫入口間重驗及舊結果轉接|C 的 binding_flow、binding_task，H/{acceptance,wiring,position_flow}。舊值、拒絕換址、衝突重讀、明示覆蓋無反寫|
|06 P/store/{lib,setting,task}、P/terminal/{input,task}、h/tasks|逐項讀綁定、確認、條件寫，Host 發一次效果，刪提案再決策與空轉 runner 方法|兩 P 的 contract、failure_injection、record_replay，H/wiring。範圍隔離、CAS、取消與清理|
|07 D/positions、P/store/lib、contracts/positions/{versions,field-catalog,mint-decimals,source-map,value-semantics}.json|唯一 catalog 解碼移入 P/store crate 的獨立靜態資源適配，Host 傳中立版本與值，欄位適用性歸 reconcile。刪 shared load_*、全局索引行為及重抄對照，五檔原樣|C/task-contract/contracts、H/acceptance、D/data。核版本、欄位、單位、精確小數、pending 缺口|
|08 C/positions-query/{query/mod,query/session,query_task,results,lib}、h/{mod,tasks,machine}|先固定目標，再逐項收斂補值與回覆關聯。以中立需求替換 QueryDispatch::Portfolio/Klend/Metrics，別留 TaskKind 轉接|C 的 query_task、src/tests/query，H/{acceptance,wiring}。改綁後目標不變、錯序與取消|
|09 P/portfolio/{reader,wire,json,http,task,lib}、P/metrics/{lib,http_source,http,task}、h/{tasks,http}|逐來源收斂八區讀取及五類補值。刪直達 lookup、重複翻譯和 Host 欄位判斷，保留原快取範圍|兩 P 的 contract、failure_injection、各自 portfolio、metrics、http_source 及 record_replay，H/acceptance。挫敗來源留缺口，負值與時段不丟|
|10 P/rpc/{exchange,position_read,task,lib}、P/klend/{read,query_read,rpc,layout,fixed}、h/{rpc,tasks}|逐項掃描、帳戶、批次、查詢解碼由對應機器回答。刪經回呼間接驅動其他操作的路線，以 Host 轉交讀取事件|rpc/{exchange,state_machine,position_read}、klend/{contract,failure_injection}、src/tests/{record_replay,vendor_vectors}。游標、slot、缺頁、截斷、精度|
|11 C/positions-query/query/seal 與 C/position-reconcile/reconcile/{mod,session,requirements,tests}、H/Cargo.toml|正式查詢目前在 seal 歸併，H 僅 dev-dependency 引用 reconcile。逐項搬歸屬、鍵正規化、同值合併、衝突、適用性到 reconcile 的對應操作，改正式接線。同片刪 seal 對應分支或 reconcile 重複式。原先獨有語意以具名不同操作保留，禁止直接把兩份結果視為相等|reconcile_flow、query_task、H/{acceptance,contract_suite}。同一帳戶只出一次，衝突雙方及來源不丟。若兩邊對同一輸入與同一問題的期望矛盾，該項未證，隔離為行為議題|
|12 C/positions-query/query/seal、D/{shapes,contracts}、P/terminal/{render,task}、h/mod|完整度只由 SealReport 出，刪 render 與 Host 對空倉、缺口的第二判斷，投影只認封存答案|H/acceptance 的完整空、partial、error、順序、文字與 JSON、既有 mutation 例，terminal/record_replay|
|13 H/position_cli、h/{position,position_io,rpc}，P/klend/{lib,observed,collateral/snapshot,position_oracle}、P/scope/{task,decode,layout,lib}、D/oracle|逐項 final B 讀取、價格需求、解碼。撤 read_observed 舊委派、read_position_snapshot 預設回退、偽造 NoExternalDecode 的 doubles 預設，保留實際 replay|klend/{position_batch,position_oracle}、scope/{decode,state_machine}、H/position_scope_{capture,cli,wiring}。同批 Clock、缺席、錯 owner、單段與拒絕分支|
|14 P/klend/{position,position_core,position_risk,position_deposit,position_withdraw,position_repay,position_borrow,collateral}、C/write-transaction/position_policy、D/position|逐動作分開協議算量與產品准入。刪相鄰 caller 重算及未用 alias。協議構造只有一條含證據計畫入口|klend/position_{core,risk,deposit,withdraw,repay,borrow}、H/position_cases/{deposit,withdraw,repay,borrow,mainnet}、position_replay。原 amount、floor、淨額及風險拒絕|
|15 P/klend/{position_scope_policy,position_farm,position_farm/layout,position_farm/metas,collateral/refresh}、C/write-transaction/{position_policy,position_task}、h/position|先搬精確准入政策，再逐項搬 stale 及 Farm 證據。刪 Host 預設 plan_position_input 回退、舊 plan_position、元件 plan_ready/plan_result 自填 ExecuteAllowed 路及純 delegate。只交帶本輪用途證據的答案|klend/position_farm、H/{position_farm_capture,position_scope_wiring,position_scope_cli}、C/position_machine。T46 缺證據與裸輸入必須仍不可取得執行權，原 UnsupportedConfiguration 負例接到唯一輸入拒絕格，Pyth 正例仍通|
|16 P/solana-tx/{task,compile,position,codec,decode,sign}、P/tx-submit/{lib,task,rpc,position}、h/position、P/klend/position_core|逐項編譯、blockhash、費租、模擬、回讀及驗簽。撤重複 compile_task、各種預設 context 委派與 Host 協議錯誤猜測，不刪有獨立語意的輸入|solana-tx/{position_codec,vectors}、tx-submit/position_rpc、klend/position_core、H/{position_harness,position_replay}。完整 envelope、上限、context floor、回讀差值|
|17 C/write-transaction/{position_digest,position_policy,position_task,position_execution}、h/tasks/authorization、D/{write,position}|逐項確認欄位、編碼、時窗、執行准入。保留 production_d1_b 正式授權來源，刪裸 digest、重複 gates 與外部可改判斷，只模擬不得製造可用確認|C/position_machine、H/{position_modes,position_flow,position_execute}、fixtures/transactions/position-{digest,wire,output}.json。逐欄變異、299999/300000、重規劃及未授權零效果|
|18 P/store/preview、h/{position,tasks/execution}、C/write-transaction/position_task|逐項 create/load/claim/記簽名/結案，同片撤 run 通用替代寫路。刪 map_load_record_error、map_claim_error 對 expired/backwards/clock 的文字搜尋，改接原因結果。保留簽後高度核對|store/preview_store、H/{position_execute,position_flow}、C/position_machine。過期、重複 claim、記錄失敗、簽後過期零送|
|19 h/{position,tasks,tasks/execution}、C/write-transaction/{position_task,position_execution}、P/tx-submit/position|唯一送達判斷歸 PositionDelivery 表。正式 signature_status 內迴圈、元件 resend_attempts、plugin resends 與獨立 resend port 同一決策一起撤，原上限放 runtime，單次適配器只收已授權凍結物。簽前重建預算另片同法|H/position_tracking、C/position_machine、tx-submit/position_rpc。原 0/1/2 次、第三次拒絕、異 bytes 零請求、Processed 不重送、矛盾簽名例移到實際預算 owner 驅動，單次 wire 斷言仍在 plugin|
|20 C/write-transaction/{intent,execute,digest,write_task,lib}、P/terminal/{input,render/write,task,lib}、h/{mod,tasks}、D/write|逐項撤已停用 v1 TTY 確認、舊 intent 執行、舊預覽投影和 runner 空方法。仍有獨立業務斷言的歷史驗證收為唯一私有規則或獨立歷史輸入機，不能保留可執行舊路。共用值與仍有效 signer v1、legacy 交易解碼不刪|C/src/tests、terminal/write_projection、H/{legacy_write_lock,write_acceptance,write_wiring,write_boundaries}。原向量、拒絕和無 I/O 全保留，不以刪掉測試解決|
|21 P/signer-client/{client,protocol,lib}、D/signer、S/server、h/{bridge,tasks/execution}|逐版搬 sign frame、請求綁定和回應。刪裸 prepare_sign_request、重複 identity/slot 映射及僅轉傳的 SignerClientPort 路。S 的 Cargo.toml 將 signer-client 的無控制權 sign codec 從現有 dev 使用改為正式依賴，S 僅取 sign codec，control 永不進 CLI|D/signer_protocol_data、signer-client/signer_client、H/{bridge_signer_socket,signer_boundary_audit,write_boundaries}、S/e2e。v1/v2 交互、錯 request 與缺槽|
|22 S/{main,server,host_internal,lib,engine}、P/openssl-signer/{lib,task,key_store,control}|逐項啟動、解鎖、鎖、狀態、簽名。引入現有 write-transaction 內的純授權功能。刪 pub fn→*_task→raw key method 多重入口及重算鎖態，保留服務資源棧|S/{engine,e2e,keychain_unlock}、openssl-signer/{key_store,evm_key}。雙向隔離、冷卻、權限、檔變、SIGTERM、稽核|
|23 同上及 P/signer-client/client、h/bridge_write|逐項配置、簽用、撤銷 event。唯一生命週期在 Signer Host，去掉公開金鑰物件操作與 CLI 端能力狀態副本|S/event_account、openssl-signer/event_account、H/{bridge_execute,bridge_signer_socket}、fixtures/transactions/signer-{protocol,event-capability}-v2.json。錯用途、過期、使用後擦除、未知與確拒的處置差異|
|24 D/bridge、C/bridge-transfer/{policy,lib}、P/cctp/{constants,quote,task,lib}、h/bridge_read|逐項路線、金額、報價與 prepare。協議限制跟產品選擇分離，刪 validate_quote、validate_fee_bound、check_measured_fee、validate_preview_time 裸 re-export 及資料建構內政策|D/bridge_data、C/bridge_machine、cctp/cctp_quote、H/{bridge_flow,bridge_modes}。四路兩模式、費限、未知成本、精確 approve|
|25 P/evm/{profile,usdc,allowance,nonce_gas,calldata,encode,event,receipt,task,lib}、h/{bridge,bridge_read,bridge_write}|逐項 allowance 觀察、費價、ABI、交易、事件及本地驗證。移除 Host decode_abi_bytes、手寫驗簽實作所在入口及裸 codec/parse_receipt 等匯出，沿用既有驗證語意，足額跳過只由 DecideApproval 判|evm/evm_{profile,allowance,codec,receipt}、H/{bridge_execute,bridge_submit_diagnostics,bridge_reconcile}。錯網、額度、費上限、錯簽與拒收|
|26 P/solana-cctp/{ata,event,fee,instruction,message,program,task,lib}、P/rpc/exchange、h/{bridge_read,bridge_write}|逐項收款帳戶、事件、費租、組裝與驗證。getTransaction 封包歸 rpc，程式與事件位置歸鏈適配。刪 Host 手拆 JSON、ATA 及重複模板核對|solana-cctp/solana_cctp_{ata,codec,event,event_account,instruction}、H/{bridge_simulate_fixtures,bridge_execute}。缺 ATA、雙簽 placeholder、程式拒絕與零廣播|
|27 P/cctp/{iris,message,task}、h/{bridge,bridge_read,bridge_write}|逐項 Iris 查詢與訊息綁定。撤兩套等待決策、重複 verify_*_attested_template、record_verified_expected 及散落 effective_message_id。模板由協議機單判，產品關聯歸 ResolveEvidence|cctp/{cctp_message,iris_attestation,iris_http_transport}、H/{bridge_iris_capture,bridge_reconcile,bridge_fault}。403、非 JSON、pending、Fast 到期、替換證明拒絕、canonical 一致|
|28 C/bridge-transfer/{digest,task}、h/{bridge,bridge_write}、P/store/{bridge,bridge_preview,lib}|逐項內容綁定、指標替換、claim 與寫進度。清除 mark/supersede 及 record_step 等重複決策和 find_digest 轉傳。store 只在鎖內核條件。另片把 load 的 persist_legacy_cleanup 還給 Host 明示許可，以同一臨界區的清理許可執行 best-effort 清理，原本持鎖的路徑不得先釋鎖再重取，保版本及時間|store/bridge_store、C/bridge_machine、H/{bridge_status,bridge_execute,bridge_fault}。舊 signed transaction fact 清理、歷史、CAS 競爭、未決不可覆蓋|
|29 C/bridge-transfer/task、h/{bridge,bridge_write}、P/evm/task、P/tx-submit/task|approve、burn、receive 各一片，把寫入意圖、收據核對和 execute gate 收回各機。同片刪 run_* 內重判與跨步共用開關。另逐一收斂廣播分類、輪詢表與診斷，撤 broadcast_artifact 的 provider 推測|H/bridge_{cli,execute,modes,fault,submit_diagnostics}。單步、簽名次數、已知拒絕與可能送出不同。Solana burn timeout 原斷言 sent_bytes.len()=1，續辦零重送|
|30 C/bridge-transfer/status、task、h/bridge_read、P/store/bridge|逐項選候選、來源歸併、入帳、續辦、重查。刪 build_status_report、rebuild_with_*、BridgeResumePlan::from_record 和儲存層各自推導同一狀態的重複分支。CAS 結果與本輪觀察分開|H/bridge_{status,resume,reconcile,fault,iris_capture}、C/bridge_machine。無原 session／preview、雙查找、已消耗未入帳、人工介入、無重燒|
|31 D/{position,bridge,contracts,shapes}、P/terminal/{position_output,bridge_output,render,lib}、H/{position_cli,bridge_cli}、h/bridge|各報表一片，刪 hosted_exit_code 與各層重複映射、報表上的判斷方法。terminal 只做唯一對外投影，前片已遷責任不再重建|D/{position_data,bridge_data,write_data,oracle_data}、terminal/{position_cli,bridge_cli,write_projection}、H/{position_docs,bridge_docs,bridge_compatibility}。對照 contracts/position/tx-output-v2.schema.json、contracts/bridge/bridge-output-v1.schema.json 與原 fixtures|
|32 C/task-contract/{contracts,lib}、D/contracts、各 lib、Cargo.toml、Cargo.lock|最後一個 descriptor 遷走同片刪 TaskKind、TaskSignature、TaskContract、WriteAuthority 共用登記、相應空檔、crate 及依賴，預期 24→23。各先前片已撤其相應項。保留 Host 分離的 binding、position preview、bridge record、bridge preview、精確簽名與廣播能力，不建集中替身|原 task-contract/tests/{contracts,position_contracts,bridge_contracts,public_surface} 按原主題隨片移到 K、D、各 owner 和 H 現有測試。H/{boundaries,public_surface,contract_suite} 驗效果入口唯一、錯接拒絕、不可越權|

**實施時的交叉約束**

- 切片編號表示責任，刪除時點由該責任轉移決定。例如最早改到某一預覽的片立刻更換該操作的資料與 caller，不能為等第 31、32 片保留舊 path。若一個舊 API 同時承載數種責任，先把其中一種直接交還 owner，其他真正獨立的責任留原位。無法獨立編譯就把該決策所有 caller 納進當片，不增加轉接期。
- 現有 public_surface.rs、compile_fail、H/tests/boundaries.rs 中會檢查文字、舊 crate、方法和權限個數。H/tests/bridge_docs.rs:937 起更明寫 24 crates、stale、278。這些結構斷言要同片改為同等嚴格的新實體、實際數量與新可見面，舊 path 的禁止性要能生效，不能刪測試、用歷史字串騙過或放寬成非空。位置資料與舊 API 的測試如不能只改接線就維持原業務斷言，先重切邊界，仍有衝突即標未證。
- 每片同步 root AGENTS.md、受影響 crate/AGENTS.md、docs/{architecture,knowledge-base-index,development}.md 和相應 README、docs/{cli,bridge,security,agent-plugin,position-output-migration,position-scope,position-stale-farm}.md、docs/signing/。先以 branch_map_rust.py --diff 核差異，按實際入口重判、更新圖及 root 索引。補缺的 C/bridge-transfer、P/{cctp,evm,solana-cctp} 四張圖，D、task-contract、terminal、signer-client、openssl-signer、store、S、H 舊圖按片刷新或隨 owner 移除。scanner 未識別本案 machine! DSL，machine_tables: 0 不代表無分支，以 SPEC 及原機器遍歷核表，未驗者保留明示。
- 對外包裝逐入口核對 skills/uniclaviger-{install,account-binding,portfolio,collateral,debt,signer,bridge-precheck,bridge-approve,bridge-burn,bridge-status,bridge-resume,bridge-receive}/SKILL.md、install 下 scripts/{install,install-skills}.sh、signer 下 scripts/keychain-unlock.py。plugin.json、package.json、.agents/plugins/marketplace.json、.claude-plugin/ 與 .codebuddy-plugin/ 各 plugin.json、marketplace.json、.muse-plugin/plugin.json 沿用原註冊。這些是邊界消費者，無新增 Runtime 業務機器。安裝與 Keychain helper 仍各守原入口，不能在 Skill 重建授權判斷。以 scripts/validate-agent-plugin.py、S/keychain_unlock、H/{position_docs,bridge_docs,bridge_compatibility} 驗證。install 的文案仍寫 six，但 installer 掃描 SKILL.md 且 validator 列十二項。文案差異單列，不縮減或擴張對外集合。
- 既有 fixtures/{positions,klend,transactions,rpc,bridge,iris-http} 唯讀重用。scripts/validate_{bridge,iris_http,evm_submit,evm_reconcile}_fixtures.py 核對來源與內容。將來各片執行相關現有測試、原 doctest 與邊界檢查，整合門為 cargo fmt --all -- --check、cargo check --locked --offline --workspace --all-targets、cargo test --locked --offline --workspace --all-targets、cargo test --locked --offline --workspace --doc。mainnet_smoke 保持 opt-in，不要求使用者操作或真實交易。

## 方法論自檢與覆蓋

### 9.1 硬不變量

下表判定設計是否有落點。沒有執行搬遷，現碼仍有缺口，不能將目標打勾為已實證。

|檢查|設計回答與工程判據|
|---|---|
|四元與粒度|齊備。物件無狀態，私有計算無副作用，單機持局部狀態，Host 僅由下層結果推進。Host 不讀 session 私有欄位|
|每個公開操作一台機|是，§2 逐項展開，包含讀取、驗證及 CRUD。僅 task machine 可進入。清查 pub、trait default、re-export、原測試替身和所有 caller，裸 helper、只轉發的 tasks/ 都不合格|
|完整宣告與推進|kernel 只統一機器與資料形式。每個非終態 × 事件有明確結果，terminal 無外出副作用，無漏格、不可達或同格重定，共目標可檢視。禁止以 open 隱藏未處理事件。以現有 query_flow 為例，5 個非終態 × 12 事件有 60 格，明列 13 格，餘 47 格須按現有拒絕或忽略語意核對，不能直接補成可接受事件|
|私有純函數及分層|是，操作旁保留判斷，Host 只接線與查表，C 不命名或驅動 P，P 不依賴另一 P 或 Host。Cargo 邊、公開變體與此三者一起查|
|Essential、accidental 與拆分|§4 依替換後仍須履行的答案劃分。換服務只影響適配及接線，改授權只改其政策 owner。不按名詞、目錄大小或可並行性拆分|
|失敗分類與恢復|單一 owner。可恢復讀取、確拒、歧義、部分結果分開。Host 表窮盡處理，不解析訊息、不使用 plugin 的 retryable 作控制|
|無 scheduling state|是，只有業務階段，時間、嘗試次數、睡眠、退避、冷卻計數歸 runtime。時窗有效性仍由授權操作判斷|
|單一 writer 及單一 now|各程序各一入口，跨程序不共享無鎖寫入。逐一驗 authority、CAS、效果唯一性、回合時間與 request id，復查讀取中的隱性清理|
|data 只含 facts|是，跨界僅值和已記錄事實，禁止 lifecycle、派生判斷、行為與可變 singleton。私有 DTO 可保留舊格式，重建索引不改答案|
|無 universal contract／相容層|撤掉集中描述符、裸 API 與 shim。原輸入、wire、歷史紀錄只走一個現役解析入口。無新 crate、持久 schema 或通用測試套件|
|三原則及權限|集中表單、接線、寫權和時源，分散業務與實作，每項抽象須消除重判、可枚舉或可獨立替換，同一政策只有一個答案。所有提案均未改寫為董事長要求|

### 9.2 可組合性與驗收

|全局不變量|局部保證及接線推出方式|仍未證的界線|
|---|---|---|
|不混錢包、不把失敗當空倉|目標固定＋事件關聯拒錯＋歸併只收同目標＋封報要求完整覆蓋，投影只讀封報|來源是否真實完整、兩套歸併所有輸入是否等價|
|模擬不能簽送，未授權不能廣播|動作只產生對應 permit＋Host 只接當前 permit＋鎖內 claim 單勝＋本地驗證與凍結成功才給送出權|外部服務實際處理、跨檔崩潰的所有交錯。不可宣稱端到端 exactly-once|
|倉位重送仍是同一筆|凍結物不可變＋原簽名查詢＋只在允許的 Absent 路徑重送＋單一預算＋簽後無回簽邊|超出既有觀察期限的鏈上結果|
|橋未知不再燒，已領不重送|交易識別保留＋只讀查證與唯一訊息核對＋未知不授新寫權＋已消耗不重送，完成還要求原有入帳證據|供應方最終性與真實到帳|
|簽名權隔離|CLI 無控制與金鑰依賴＋通道、身分、用途驗證＋一次能力消耗＋零秘密輸出|目標作業系統與 provider 真實可用性|

純搬遷只用既有 oracle。已有純函數有限表按原例窮舉，大值域保留原向量、邊界與不變量。沿用已有 bounded exhaustive walker 和 scripted doubles，按原深度逐步查 permit、終態、遲到、重複與零效果。交付時記錄實際深度、等價合併、漏格和未覆蓋路徑，fake clock 驗邊界，fixture 驗協議理解。無現成覆蓋就列未證，只有新增決策、行為變更或缺陷回歸才另訂相應局部測試。不能以新增黃金輸出、全套重播、測試數量或使用者試跑替代。

### 9.3 本次無 R#，依原話及交辦約束逐項對應

|原話片段／約束|設計覆蓋|工程驗證方向|
|---|---|---|
|「按照新的architecture methodology」|§2–5、§9.1 四元、五層與唯一政策|宣告完整、可見性、依賴和替換影響範圍|
|「就 uniclaviger這個專案」及約束 1|§1、§2、§8 全入口、兩程序、工具及外部面|既有 acceptance、位置與橋案例、signer、manifest 及 docs|
|「提出完整的搬遷、重構意見」及約束 2、3|§6–8 每項 owner、舊路徑、先後、maps、oracle|逐片清退、原業務斷言、無跨片 shim|
|「使其符合我們最佳實踐之中的粉本設計」及約束 4|§9.1–9.2 逐項不變量|局部可判定、接線次序、負例、未證界線|
|約束 5 與階段限制|只交本原稿，外部行為凍結|原工作樹及 HEAD 複核無變動，未寫計畫或程式|

## 待主任／董事長決定事項

無。本案以既有行為不變為前提。安裝文案數量、根索引的預覽敘述與實際入口差異已分列，均不在搬遷中變更對外行為。若後續發現同一業務輸入確有互斥斷言，僅隔離該決策，帶兩個可觀察結果與成本另報，不自行放寬驗收。
