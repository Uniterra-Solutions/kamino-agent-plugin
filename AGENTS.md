# uniclaviger — project knowledge base index

This project is a Rust 2024 workspace split into 24 crates by five layers of responsibility (`crates/<layer>/<crate>`): `kernel`, `data`, `components`, `plugins`, and `host`, plus the read-only `vendor/klend` snapshot excluded from workspace/build. `host` provides two independent binaries: `uniclaviger` (CLI Host: read-only queries, binding, reports, the four v2 position-management commands, and the cross-chain bridge commands; does not read keys) and `uniclaviger-signer` (independent Signer Host: owns encrypted key decryption/signing, dual Solana/EVM slots, ephemeral event-account capability, and the control socket).

This file only provides the project overview and index and **does not repeat any member's branch table**; each crate's decision branch table, citations, and selection diagrams are in its directory's `AGENTS.md` (the `study` block is maintained by the `engineering-judgement-toolkit/manage-repo-knowledge-base` script). Product requirements and acceptance text are in `plans/` (read-only design history); public guides are indexed in `docs/README.md` (getting-started, agent-plugin, cli, bridge, security, signing, architecture, development).

## Five-layer 24-crate architecture map and dependency direction

Dependencies point only inward from outside; layer boundaries are enforced by Cargo package boundaries and `compile_fail` doctests/source-scan tests:

- `kernel` (1 crate): no dependencies; only the `machine!`/`data!` form macros and form validation, no business nouns.
- `data` (1 crate): depends on `kernel`; pure cross-boundary data shapes, checked construction, and contracts; no judgement methods. Includes frozen bridge data (`bridge.rs`, `bridge-output/v1`) and signer v1/v2/event-account protocol data.
- `components` (6 crates): depend on `kernel`, `data`, and the shared declaration `task-contract`; each capability exposes only its own task state machine, does no I/O, and never names plugins/host. `bridge-transfer` is pure route-list/ListRoutes, CheckProtocolAmount amount/fee-bound, QuoteTransfer quote/cost and PrepareTransfer precondition/prepare policy, digest, status and write-step state-machine logic.
- `plugins` (14 crates): depend on `kernel`, `data` (and shared declarations); each encapsulates external I/O boundaries or domain rules plus task state machines; plugins do not depend on each other (`scope` depends only on `kernel`, `data`; `openssl-signer` is used only by Signer Host; `cctp`, `evm`, and `solana-cctp` are independent bridge plugins; `evm` holds Ethereum Mainnet and Arbitrum One as two immutable profiles).
- `host` (2 crates): the only assembly layer, injecting clock/I/O/store/signer/transport and coordinating through public task contracts; `uniclaviger-signer` does not depend on CLI Host.

| Layer | crate (package) | Responsibility and entry summary | Branch rows (pre-bridge snapshot) | Knowledge base |
| --- | --- | --- | ---: | --- |
| kernel | `crates/kernel/form` (`uniclaviger-kernel`) | `machine!`/`data!` declarations, `validate_machine*`/`validate_data`, explicit `reject`/`ignore` cells and compile-time form checks | 69 | [`crates/kernel/form/AGENTS.md`](crates/kernel/form/AGENTS.md) |
| data | `crates/data/shared` (`uniclaviger-data`) | `shapes`/`contracts`/`positions` (pure DTO shapes and neutral version constants)/`write` (v1)/`position` (v2 frozen shapes, errors, in-memory `DepositCollateralFacts`/`WithdrawCollateralFacts`/`RepayFacts`/`BorrowFacts`, `tx-output/v2`)/`bridge` (frozen CCTP routes/amounts/quotes/records/previews/reports, `bridge-output/v1`; I24b records explicit quote bounds without construction policy)/`oracle`/`signer` (v1 + v2 dual-slot/event-account protocol data) pure data; I17b removes the v2 confirmation domain constant from data and keeps hex codec generic | 928 | [`crates/data/shared/AGENTS.md`](crates/data/shared/AGENTS.md) |
| components | `crates/components/task-contract` | component-layer shared abstract task, write authority (including separate bridge record/preview authorities), signer/broadcast capability declarations, result classification (branchless declaration crate; CreateQueryTarget withdrawn into FreezeTarget in I08a, CollectPortfolio withdrawn into ReadSections in I09a, CollectMetrics withdrawn into ReadObligationPnl in I09b, ReconcilePositions withdrawn in I11a, SealReport withdrawn into the SealReport operation in I12, PlanKlendDepositCollateral withdrawn into DepositCollateral in I14a, PlanKlendWithdrawCollateral withdrawn into WithdrawCollateral in I14b, ProjectWriteOutput withdrawn in I20c) | 0 | [`crates/components/task-contract/AGENTS.md`](crates/components/task-contract/AGENTS.md) |
| components | `crates/components/wallet-binding` | address validation (independent closed `validate_address_flow` machine/session), Bind (independent closed `bind_flow` machine with typed results), View (independent closed read-only `view_flow` machine `Requested`->`Read`->`Found`/`Unbound`/`SettingUnreadable` with private displayable-fact judgement), Unbind (independent closed `unbind_flow` machine `Requested`->`Read`->`(Commit)`->`(Reread)` with typed `Cleared`/`Unbound`/`Conflict`/`WriteFailed` and private current-scope judgement), ResolveWallet (independent closed `resolve_wallet_flow` machine: explicit wallet pure `Select` with no Read permit else one `Read`, typed `Selected`/`Unbound`/`SettingUnreadable` and private explicit-priority/read judgement without write-back), `BindingTaskSession`/`ViewBindingSession`/`UnbindBindingSession`/`ResolveWalletSession`; depends only on `kernel`/`data` | 162 | [`crates/components/wallet-binding/AGENTS.md`](crates/components/wallet-binding/AGENTS.md) |
| components | `crates/components/positions-query` | independent closed FreezeTarget target machine/session (`freeze_target_flow`; Target/Unbound/SettingError, private wallet/scope/revision/request judgement), independent closed SealReport operation (`seal_report_flow`; Complete/Partial/Error/InvalidEvidence with the single coverage, empty-set evidence, gap, missing-required-field and stable-ordering judgement), neutral section, account-evidence and field-supplement requirements and reply correlation, query task state machine; I08e closes reply source/correlation, supplement closeout and cancellation in the query owner with typed Host query events; I11a–I11f route attribution and same-account identity through the Host ReconcilePositions permit before field planning and sealing and consume the single full-reconcile observations/conflicts/issues/applicability answer (no query-only projection, catalog/gap separation or second issue mapping); I12 consolidates issue normalization/InvalidEvidence/error sealing in SealReport and drives it through `QueryDispatch::Seal`/`AcceptSealed` with sealed `Report` facts projected by terminal | 155 | [`crates/components/positions-query/AGENTS.md`](crates/components/positions-query/AGENTS.md) |
| components | `crates/components/position-reconcile` | position ownership, attribution and same-account cross-source identity, shared private key-normalization (`normalize_dataset_keys`), same-value merge (`merge_record_observations`), conflict detection/canonicalization (`detect_conflicts_in_record`, canonical pair/sort/dedup) and complete catalog/issue mapping under one full reconciliation semantics; `ReconcileTask::attribute_dataset(dataset, field_catalog, source_map)` derives `AttributedDataset` from the same closed `reconcile_flow` session as `ReconcileTask::run` (Host supplies `FieldCatalog` and `SourceMap`), source corroboration retention, deduplication, conflicts with both observations/sources preserved, single field/product/account/display-group applicability facts derived from the same pipeline and reconciliation task | 83 | [`crates/components/position-reconcile/AGENTS.md`](crates/components/position-reconcile/AGENTS.md) |
| components | `crates/components/write-transaction` | intent validation, DepositCollateral intent/increment/risk admission operation (`deposit_collateral_flow`), WithdrawCollateral intent/limit/risk admission operation (`withdraw_collateral_flow`), Repay cap/no-debt/debit/result/risk admission operation (`repay_flow`), Borrow collateral/new-target/net-receipt/risk admission operation (`borrow_flow`) and exact Scope/extension execution admission policy (`AssessPlan`/`assess_plan_flow`), v2 confirmation digest/TTL/claim, policy bounds, single-sign/no-resign and Host-facing delivery status transitions without resend scheduling counters (v2 position task only; the deleted v1 confirmation/execution historical validation is crate-private test-only); I19a moves resend budget/status sequence and terminal delivery classification to Host PositionDelivery; I19b moves the pre-sign rebuild budget/counter to Host PositionDelivery and leaves `blockhash_changed_before_sign` consuming the runtime budget fact with the original event/rejection unchanged; I17a binds confirmation fields/purpose/policy in position_digest/position_task and closes position_policy/confirmation/execution machines; I17b makes position_digest the single owner of the fixed confirmation domain, canonical encoding, nonce/time fields and digest derivation/verification; I17c makes position_digest's private PositionConfirmationWindow the single owner of the fixed 300000 ms execution-authorization window and validity judgement; I17d makes position_execution_flow the single owner of execute admission, one-time claim, post-sign irreversibility and replan refusal and deletes the separate request-policy machine and external claim/verification gates; I20d removes the separate historical execute module by folding `historical_write_execution_flow`/`valid_self_transition` into `write_task::historical`, deletes unused forwarding alias/dead getters and drops the unused task-contract Cargo edge (component depends only on kernel/data); I22a adds the pure `MatchIdentity`/`AuthorizeSignature`/`AuthorizeEventUse` authorization operations with public identity/purpose/digest facts only | 451 | [`crates/components/write-transaction/AGENTS.md`](crates/components/write-transaction/AGENTS.md) |
| components | `crates/components/bridge-transfer` | closed `list_routes_flow`/`ListRoutesTask` route-permission operation (four bidirectional native-USDC routes, product direction refusal), closed `check_protocol_amount_flow`/`CheckProtocolAmountTask` amount/fee-bound operation, closed Terms→Costs `quote_transfer_flow`/`QuoteTransferTask` quote/cost-policy operation (Standard/Fast mode, standard zero fee, Fast capacity refusal, quote bounds and explicit unknown-cost answers), closed `prepare_transfer_flow`/`PrepareTransferTask` precondition/prepare operation (Recipient→Quote→(Allowance), Ready/ApprovalNeeded/Gaps/MissingRecipient/InvalidQuote), per-step digest/preview binding, simulation/execution state machines, attestation status/resume planning and durable step sessions | 529 | [`crates/components/bridge-transfer/AGENTS.md`](crates/components/bridge-transfer/AGENTS.md) |
| plugins | `crates/plugins/portfolio` | Closed ReadSections operation machine (`read_sections_flow`; one GET, eight sections parse/translate/gaps, explicit reject cells, no `open`) receiving one Host-validated endpoint URL, transport and decoded mint decimals values | 80 | [`crates/plugins/portfolio/AGENTS.md`](crates/plugins/portfolio/AGENTS.md) |
| plugins | `crates/plugins/klend` | KLend account scan/decode/arithmetic (Host-forwarded scan page and reserve-account read events, event-driven `ReadSnapshotTask` final-batch read, `DescribePricesTask` price demand and typed decoder-evidence fact validation without raw Scope layout decode), protocol quantity calculation and evidenced transaction planning (deposit, withdraw, repay and borrow emit in-memory facts for write-transaction admission), stale refresh and Farm V2 sync, `DescribePostAccountsTask`/`ValidateSimulationTask` T24 and Farm post-account demand/readback validation operations, and admission evidence/config facts (no execution allowlist policy) | 275 | [`crates/plugins/klend/AGENTS.md`](crates/plugins/klend/AGENTS.md) |
| plugins | `crates/plugins/metrics` | Metrics five-endpoint supplemental reads, closed ReadObligationPnl, ReadVaultPnl, ReadVaultMetrics, ReadLiquidityPnl and ReadStrategyMetrics operation machines (`read_obligation_pnl_flow`, `read_vault_pnl_flow`, `read_vault_metrics_flow`, `read_liquidity_pnl_flow`, `read_strategy_metrics_flow`; explicit rejects, no `open`), source quality/catalog unit/missing reasons; receives one Host-validated endpoint URL, transport and decoded field catalog values | 143 | [`crates/plugins/metrics/AGENTS.md`](crates/plugins/metrics/AGENTS.md) |
| plugins | `crates/plugins/scope` | Scope OraclePrices single entry decode, checked price facts with in-memory decoder-evidence binding, `SimulationOnly` | 44 | [`crates/plugins/scope/AGENTS.md`](crates/plugins/scope/AGENTS.md) |
| plugins | `crates/plugins/rpc` | JSON-RPC/URL/timeout/error classification, closed ReadAccount account operation (`read_account_flow`, getAccountInfo content or absence evidence), closed ReadBatch single-batch operation (`read_batch_flow`, getMultipleAccounts demand/response correlation, slot floor, absence and truncation rejection), closed ScanAccounts page operation (`scan_accounts_flow`), closed CheckNetwork network verification (`check_network_flow`) and closed ReadTransaction transaction observation (`read_transaction_flow`) for single-endpoint reads; receives one Host-validated endpoint and returns typed classes only (Host retry table decides retry); closed `open` with explicit reject cells | 505 | [`crates/plugins/rpc/AGENTS.md`](crates/plugins/rpc/AGENTS.md) |
| plugins | `crates/plugins/solana-tx` | closed CompilePosition (`compile_position_flow`), VerifyFrozen (`verify_frozen_flow`), DecodeMessage (`decode_message_flow`) and DecodeTransaction (`decode_transaction_flow`) operations: legacy/v0/ALT compilation, full envelope, fixed payer/signer and KLend allowlist excluding bridge programs, 1,232-byte limit, digest, strict local verification/freeze and canonical decode | 133 | [`crates/plugins/solana-tx/AGENTS.md`](crates/plugins/solana-tx/AGENTS.md) |
| plugins | `crates/plugins/tx-submit` | single closed ReadBlockhash operation (`getLatestBlockhash` with explicit context floor), single closed QuoteFee and QuoteRent operations (`getFeeForMessage`/`getMinimumBalanceForRentExemption` with explicit context floor and optional lamport bound), single closed Simulate operation (`simulateTransaction` over the complete zero-placeholder envelope with explicit context floor and optional required post accounts) plus balance/send (single-shot frozen-object adapter; Host PositionDelivery owns resend/pre-sign rebuild budgets and terminal delivery classification)/status and classification; typed result classes only (Host Solana retry table decides retry), closed `open` with explicit reject cells | 249 | [`crates/plugins/tx-submit/AGENTS.md`](crates/plugins/tx-submit/AGENTS.md) |
| plugins | `crates/plugins/cctp` | Circle CCTP V2 protocol constants (no second business route table; route permission belongs to bridge-transfer `ListRoutes`), protocol fee/rate terms calculation and post-submit mode results only (quote policy belongs to bridge-transfer `QuoteTransfer`), burn-message binding, public Iris attestation/fee queries, Iris endpoint validation/classification/bounded diagnostics | 308 | [`crates/plugins/cctp/AGENTS.md`](crates/plugins/cctp/AGENTS.md) |
| plugins | `crates/plugins/evm` | Ethereum Mainnet/Arbitrum One immutable profiles, received EVM endpoint validation/profile binding, closed ValidateAsset (`validate_asset_flow`/`ValidateAssetTask`), ValidateSpender (`validate_spender_flow`/`ValidateSpenderTask`), BuildApproval (`build_approval_flow`/`BuildApprovalTask`), BuildBurn (`build_burn_flow`/`BuildBurnTask`), BuildReceive (`build_receive_flow`/`BuildReceiveTask`), ValidateCall (`validate_call_flow`/`ValidateCallTask`), DecodeAbiBytes (`decode_abi_bytes_flow`/`DecodeAbiBytesTask`), VerifyNetwork (`verify_network_flow`/`VerifyNetworkTask`), ReadNonce (`read_nonce_flow`/`ReadNonceTask`), ReadFeeQuote (`read_fee_quote_flow`/`ReadFeeQuoteTask`), EstimateGas (`estimate_gas_flow`/`EstimateGasTask`), ReadAllowance (`read_allowance_flow`/`ReadAllowanceTask`), DecideApproval (`decide_approval_flow`/`DecideApprovalTask` Skip/ExactAmount/UnsupportedSource/WrongSpender), EncodeTransaction (`encode_transaction_flow`/`EncodeTransactionTask`), DecodeTransaction (`decode_transaction_flow`/`DecodeTransactionTask`), VerifyAndFreeze (`verify_and_freeze_flow`/`VerifyAndFreezeTask`), VerifySignature (`verify_signature_flow`/`VerifySignatureTask`), ExtractDeposit (`extract_deposit_flow`/`ExtractDepositTask`), ExtractBurn (`extract_burn_flow`/`ExtractBurnTask`), ExtractReceive (`extract_receive_flow`/`ExtractReceiveTask`), ExtractBurnCandidates (`extract_burn_candidates_flow`/`ExtractBurnCandidatesTask`), ExtractApproval (`extract_approval_flow`/`ExtractApprovalTask`), ParseReceipt (`parse_receipt_flow`/`ParseReceiptTask`) and ReadReceipt (`read_receipt_flow`/`ReadReceiptTask`) operations, nonce/gas bounds, EIP-1559 encode/decode, receipts/events, local ECDSA signature/signer-role verification; I25f adds `VerifySignature` and removes Host handwritten verification; typed result classes only (Host EVM retry table decides retry), closed `open` with explicit reject cells | 966 | [`crates/plugins/evm/AGENTS.md`](crates/plugins/evm/AGENTS.md) |
| plugins | `crates/plugins/solana-cctp` | Solana CCTP V2 program/account layout, closed AssessFees (`assess_fees_flow`/`AssessFeesTask`: Solana fee/rent account sizes and explicit fee/rent check; Host keeps no duplicate rent-estimate/account-size judgement), closed ResolveRecipient (`resolve_recipient_flow`/`ResolveRecipientTask`: canonical native-USDC ATA derivation and observed ATA/mint existence/owner/mint/frozen/derivation checks reused by `PlanBurn`/`PlanReceive`; Host keeps no manual ATA derivation/parsing), closed ExtractSent (`extract_sent_flow`/`ExtractSentTask`), ExtractReceived (`extract_received_flow`/`ExtractReceivedTask`), CheckEventAccount (`check_event_account_flow`/`CheckEventAccountTask`) and MatchEventTemplate (`match_event_template_flow`/`MatchEventTemplateTask`), closed PlanBurn (`plan_burn_flow`/`PlanBurnTask`: burn validation/recipient/fee checks and deposit_for_burn instruction plan), PlanReceive (`plan_receive_flow`/`PlanReceiveTask`), Compile (`compile_flow`/`CompileTask`: canonical legacy message/digest/required signers), AssembleBurn (`assemble_burn_flow`/`AssembleBurnTask`: two-signature burn layout + frozen envelope) and AssembleReceive (`assemble_receive_flow`/`AssembleReceiveTask`: single-signer receive frozen envelope); legacy encoding and local Ed25519 verification over frozen bytes remain | 351 | [`crates/plugins/solana-cctp/AGENTS.md`](crates/plugins/solana-cctp/AGENTS.md) |
| plugins | `crates/plugins/signer-client` | Unix sign socket client (`GetIdentity`/`SignMessage` v1 and versioned v2 slot/EVM/event-account requests) and the single control-free v1/v2 sign wire codec: four closed v1 codec/binding operations (`prepare_request_flow`/`PrepareRequestTask`, `decode_request_flow`/`DecodeRequestTask`, `encode_reply_flow`/`EncodeReplyTask`, `validate_reply_flow`/`ValidateReplyTask`) plus four closed v2 operations (`encode_request_v2_flow`/`EncodeRequestV2Task`, `decode_request_v2_flow`/`DecodeRequestV2Task`, `encode_reply_v2_flow`/`EncodeReplyV2Task`, `validate_reply_v2_flow`/`ValidateReplyV2Task`) owning v2 frame/slot/expected-identity/capability binding, plus private closed one-exchange client flows (`get_identity_v1_flow`, `sign_message_v1_flow`, `get_identity_v2_flow`, `sign_message_v2_flow`, I22e; `allocate_event_account_flow`, I23a; `sign_event_account_flow`, I23b; `retire_event_account_flow`, I23c) with no retry/re-sign on refusal or disconnect; no keys, passphrase, OpenSSL, or control protocol; formally consumed by both CLI Host and Signer Host sign paths | 187 | [`crates/plugins/signer-client/AGENTS.md`](crates/plugins/signer-client/AGENTS.md) |
| plugins | `crates/plugins/openssl-signer` | OpenSSL EVP encrypted PKCS#8 Ed25519 (Solana slot) and secp256k1 EVM ECDSA decryption/signing/verification, ephemeral event-account generation/signing, key-file permissions, passphrase zeroize/mlock; I22a closes startup Probe/Harden/InspectKey task machines (`probe_flow`/`ProbeTask`, `harden_flow`/`HardenTask`, `inspect_key_flow`/`InspectKeyTask`) and withdraws the old bare function/task-wrapper/raw-helper chain; I22b closes unlock key operations `unlock_primary_flow`/`UnlockPrimaryTask` and `unlock_secondary_flow`/`UnlockSecondaryTask` plus protected-input `request_unlock_flow`/`RequestUnlockTask` (moved tty/fd reading from Signer Host) and withdraws bare `unlock_key`/`unlock_evm_key` and task wrappers; I22c closes cached key destruction operation `destroy_key_flow`/`DestroyKeyTask` (`DestroyKeyInput::{Primary, Secondary}` -> `DestroyKeyOutcome::Destroyed`) consuming unlocked slot keys through `wipe`; I22d removes the legacy `ControlResponse::Status { locked }` shape so status answers only through Signer Host `StatusTask`; I22e closes single `sign_message_flow`/`SignMessageTask` and `sign_digest_flow`/`SignDigestTask` provider operations and withdraws raw key signing methods/bare functions; I23a closes `generate_event_key_flow`/`GenerateEventKeyTask` and `generate_handle_flow`/`GenerateHandleTask` and withdraws bare `generate_event_account_key`/`random_event_account_handle` and public `EphemeralEventKey` key-object methods; I23b closes `sign_event_flow`/`SignEventTask` and withdraws bare `sign_event_account_message` | 258 | [`crates/plugins/openssl-signer/AGENTS.md`](crates/plugins/openssl-signer/AGENTS.md) |
| plugins | `crates/plugins/store` | static positions catalog resource adapter (`load_versions_flow`/`load_field_catalog_flow`/`load_decimals_flow`/`load_sources_flow`/`load_semantics_flow` decoding the five embedded catalog files only here), closed `read_binding_flow` ReadBinding lock-in read with typed absent/corrupt/invalid-version/insecure/unavailable outcomes, closed `commit_binding_flow` CommitBinding locked compare/atomic replace with typed Committed/Corrupt/Insecure/RevisionConflict/NotSubmitted/Uncertain outcomes and sole shared-setting writer, closed `create_position_preview_flow` CreatePositionPreview single create-only preview operation with typed Created/Exists/RevisionConflict/IllegalTransition outcomes (generic `PreviewStoreTask::run` removed), closed `load_position_preview_flow` LoadPositionPreview operation with typed Loaded/Missing/BadVersion/IllegalTransition outcomes and typed reason (generic `PreviewStoreTask::load` removed), closed `claim_position_preview_flow` ClaimPositionPreview CAS claim operation with typed Claimed/ExpiredAtClaim/RevisionConflict/IllegalTransition outcomes (message-text `map_claim_error` removed), closed `record_position_signature_flow` RecordPositionSignature compare-append operation with typed Recorded/RevisionConflict/IllegalTransition outcomes and shared record rebuild (old `PreviewStoreTask::record_signature` removed), closed `close_position_preview_flow` ClosePositionPreview compare-close operation with typed Closed/RevisionConflict/IllegalTransition outcomes (old `PreviewStoreTask::outcome` generic path removed), and separate `bridge-transfers/v1` durable record + `bridge-previews/v1` immutable preview tasks | 651 | [`crates/plugins/store/AGENTS.md`](crates/plugins/store/AGENTS.md) |
| plugins | `crates/plugins/terminal` | root command recognition plus position and bridge argv option parsing/refusal matrix (including shared signer-socket flag syntax/path validation and execute-only flag-over-environment resolution), closed ReadAddress and ConfirmRebind operation machines, `tx-output/v2`/`bridge-output/v1`/`cli-output/v1` projection reading sealed `Report` facts only with no second empty/gap judgement, exit codes, sensitive scan; I20c removes old v1 preview/report projection entries (keeping only current output entries and crate-private test-only historical pure render rules for original text/JSON vectors); I20d removes the root `historical_write_confirmation_flow` re-export while the non-executable table stays only under `task` | 528 | [`crates/plugins/terminal/AGENTS.md`](crates/plugins/terminal/AGENTS.md) |
| host | `crates/host/cli` (`uniclaviger-host`) | Host actor, sole runtime `now`, request-id, preview-nonce and bridge resource-id entry (`RuntimeNow` in `host/mod.rs`; one sampled timestamp passed per logical event; single request-id constructor, preview-nonce sequence/format owner and bridge resource-id constructor; Host runtime pending EVM nonce request/configuration and single PositionDelivery table with runtime resend-sequence/status-query and pre-sign rebuild budgets), exclusive write authority, lifecycle, Host runtime endpoint source selection/shared HTTP format validation/GET adapters for read-only Solana RPC/Portfolio/Metrics and final position RPC acceptance, Host RPC retry table (ReadAccount/ScanAccounts page/ReadBatch single batch/CheckNetwork/position read), Host EVM retry table for bridge EVM reads, Host Solana retry table for bridge Solana RPC reads, bridge EVM endpoint validation/profile binding and CCTP Iris pass-through, plugin assembly, and `uniclaviger` CLI dispatch supplying environment candidates and consuming terminal-parsed commands/parameters (including the resolved execute-only signer socket and bridge orchestration), plus Host-loaded catalog versions/field/decimals values injected into query/reconcile/metrics/portfolio, Host-driven ReconcilePositions attribution and SealReport dispatch before query sealing (formal position-reconcile dependency, TaskKind::ReconcilePositions/TaskKind::SealReport, no Host second empty/gap judgement); I20d deletes legacy v1 HostTasks/RealTaskRunner empty methods (`signer_identity`/`sign_message`/`assemble_signed_transaction`/`submit_transaction`/`resend_transaction`/`signature_status`), the duplicate `RealTaskRunner::freeze_target` forwarding override and the unused `sha3` Cargo edge while keeping Host-separated binding/preview/record/signer/broadcast ports; I25f routes EVM local signature verification/freeze only through evm operations and removes Host handwritten secp256k1 verification; I26a routes Solana recipient ATA derivation/existence/owner/mint checks only through solana-cctp ResolveRecipient and removes Host manual ATA derivation/parsing/duplicate checks; I26b routes Solana event extraction/event-account status/template comparison and fixed program/event-position lookup only through solana-cctp operations and removes Host duplicate template check and manual instruction scanning; I26c routes Solana fee/rent account sizes and checked/unknown rent facts only through solana-cctp AssessFees and removes Host duplicate fee/rent judgement and hardcoded account sizes; I26d routes Solana burn/receive planning, compilation and frozen envelope assembly only through solana-cctp PlanBurn/PlanReceive/Compile/AssembleBurn/AssembleReceive operations and removes Host direct assembly calls while keeping solana-tx allowlist KLend-only | 1483 | [`crates/host/cli/AGENTS.md`](crates/host/cli/AGENTS.md) |
| host | `crates/host/signer` (`uniclaviger-host-signer`) | `uniclaviger-signer` (`serve`/`unlock`/`lock`/`status`), separated sign/control sockets, v1/v2 protocol with independent Solana/EVM key slots, formal dependency on the control-free `uniclaviger-signer-client` sign codec (sign frames decode/encode only through its v1/v2 operations; control framing/slot tags stay local, control never enters CLI), persistent-keyless ephemeral event-account capability, single monotonic elapsed runtime `now` entry (`RuntimeNow` in `server.rs`, never mixed/subtracted with CLI wall-clock time) and single runtime event-account handle issuer (`RuntimeHandles` in `host_internal.rs`), carries Host-minted request ids unchanged and constructs no transaction nonce, cached slot lock state machine, audit, closed `serve_flow` startup/shutdown operation machine with `SignerServeSession` reverse-order service resource stack (I22a), and single `unlock_flow`/`UnlockTask` unlock operation machine with one-shot `unlock_command` backed by openssl-signer protected `RequestUnlockTask` and runtime `CooldownEffective` event (I22b), and single `lock_flow`/`LockTask` lock operation machine with single `lock_command` typed entry and openssl-signer `DestroyKeyTask` key destruction (I22c), and single `status_flow`/`StatusTask` status query operation machine with single `status_command` typed entry returning only public identity/state and rejecting missing slots or unsupported providers (I22d), and single `get_identity_v1_flow`/`GetIdentityV1Task`, `sign_message_v1_flow`/`SignMessageV1Task`, `get_identity_v2_flow`/`GetIdentityV2Task` and `sign_message_v2_flow`/`SignMessageV2Task` sign operation machines using write-transaction `MatchIdentityTask`/`AuthorizeSignatureTask` and one openssl-signer provider call with audit, removing old raw engine sign/identity entries (I22e), and single `allocate_event_flow`/`AllocateEventTask` event-allocation operation machine validating channel/version/Solana burn purpose/main slot then generating one-time in-memory key and runtime handle through openssl-signer `GenerateEventKeyTask`/`GenerateHandleTask` without signing or granting slot use, removing old public `SignerEngine::allocate_event_account` (I23a), and single `sign_event_flow`/`SignEventTask` event-signing operation machine consuming `AuthorizeEventUseTask` and openssl-signer `SignEventTask` to sign once, verify, wipe and audit with no slot promotion, removing old public `SignerEngine::sign_event_account` (I23b), and single `retire_event_flow`/`RetireEventTask` event-retirement operation machine owning explicit protocol retirement, fixed 300000 ms expiry cleanup and service-end wipe with original wipe/audit order, no rent reclaim and removal of old public `SignerEngine::retire_event_account`/`tick_event_accounts`/`wipe_event_accounts_for_process_end` (I23c); does not depend on CLI Host | 557 | [`crates/host/signer/AGENTS.md`](crates/host/signer/AGENTS.md) |

Original 20 members had 1,774 retained branch rows before the bridge additions; candidates judged internal-unobservable or duplicate implementation details in each crate's table have been collapsed by the script's `--prune` and keep fingerprints in `<!-- branch-map: … -->` records. `vendor/` is not a workspace member (`exclude`) and gets no branch table.

### Knowledge base boundary and scanner tool limits

- Each existing member's `AGENTS.md` contains a `## Branches` table and one rendered mermaid `flowchart TD` per entry inside `<!-- study:begin -->`; `id`/site/trigger/branch-map are owned by the script, authors only fill branch/behaviour/example and necessary `partial:` notes.
- This repository's `uniclaviger_kernel::machine!` uses a custom table DSL (`initial`/`states`/`terminal`/`events`/`open`/`transitions`, plus optional explicit `reject`/`ignore` cell sections), not the scanner's built-in expanded `machine X; table { Row => { Event => Cell } }` form; the scanner reports `machine_tables: 0` for all crates and counts `machine!` under `macros_unexpanded`. Therefore state-machine transition cells are not in the automatic table, and **complete legal state-machine transitions are defined by each crate's `src/task.rs`/`*_task.rs` source and `machine!` declaration**; tables and diagrams list only observable branches in functions and never fabricate transition rows.
- Each member's table keeps the crate's main public entries and observable branches; deep parser/renderer/math helpers judged not to create caller-observable differences (or projected uniformly by higher contracts) have been pruned. If behavior changes later, `--diff` reports added or changed candidates and each row is re-judged.
- **Knowledge base stale state after I11/I12/I13a/I13b/I13c/I14a/I14b/I14c/I14d/I11f (honest):** the generated branch table for `crates/plugins/solana-cctp/AGENTS.md` was refreshed through I26d (351 branch rows / 31 test rows); `crates/components/bridge-transfer/AGENTS.md` was refreshed through I24d (529 branch rows / 21 test rows); `crates/plugins/evm/AGENTS.md` was refreshed through I25f (966 branch rows / 51 test rows); `crates/host/cli/AGENTS.md` was refreshed through I26d (1483 branch rows / 344 test rows). Under I02a, I02b, I02c, I03a, I03b, I03c, I03d, I03e, I03f, I03g, I04a, I04b, I04c, I04d, I05a, I05b, I05c, I05d, I05e, I06a, I06b, I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b and I23c `crates/plugins/terminal/AGENTS.md`, `crates/host/cli/AGENTS.md`, `crates/components/wallet-binding/AGENTS.md`, `crates/components/task-contract/AGENTS.md`, `crates/plugins/store/AGENTS.md`, `crates/plugins/rpc/AGENTS.md`, `crates/plugins/klend/AGENTS.md`, `crates/plugins/scope/AGENTS.md`, `crates/plugins/evm/AGENTS.md`, `crates/plugins/cctp/AGENTS.md`, `crates/plugins/tx-submit/AGENTS.md`, `crates/plugins/portfolio/AGENTS.md`, `crates/plugins/metrics/AGENTS.md`, `crates/plugins/solana-tx/AGENTS.md`, `crates/data/shared/AGENTS.md`, `crates/components/positions-query/AGENTS.md`, `crates/components/position-reconcile/AGENTS.md`, `crates/plugins/openssl-signer/AGENTS.md` and `crates/host/signer/AGENTS.md` were refreshed with `branch_map_rust.py --write` and re-judged; their final `--diff` is clean (terminal 528 branch rows / 81 test rows, host 1515 branch rows / 344 test rows, wallet-binding 162 branch rows / 40 test rows, task-contract 0 branch rows / 27 test rows, bridge-transfer 457 branch rows / 19 test rows, store 651 branch rows / 81 test rows, host/signer 557 branch rows / 27 test rows, openssl-signer 258 branch rows / 27 test rows, signer-client 187 branch rows / 24 test rows, rpc 505 branch rows / 73 test rows, klend 275 branch rows / 123 test rows, scope 44 branch rows / 14 test rows, evm 601 branch rows / 49 test rows, cctp 370 branch rows / 25 test rows, tx-submit 249 branch rows / 44 test rows, portfolio 80 branch rows / 38 test rows, metrics 143 branch rows / 71 test rows, solana-tx 133 branch rows / 37 test rows, data/shared 938 branch rows / 100 test rows, write-transaction 451 branch rows / 47 test rows, positions-query 155 branch rows / 43 test rows, position-reconcile 83 branch rows / 37 test rows). I24a refreshed data/shared (938/100), bridge-transfer (457/19), cctp (370/25), terminal (528/81), evm (601/49) and host (1515/344) maps with re-judged new rows and clean `--diff`; I24b added CheckProtocolAmount to bridge-transfer, moved amount/fee-bound policy out of cctp/data quote construction and Host duplicate checks, and refreshed data/shared (928/100), bridge-transfer (534/21), cctp (308/25), host (1498/344) and terminal (528/81) maps with re-judged new rows and clean `--diff`; I24c added QuoteTransfer to bridge-transfer, moved Standard/Fast mode, standard fee, Fast capacity, quote bounds and unknown-cost policy out of cctp into the owner, withdrew `CheckProtocolAmountInput::Quote` and Host `cctp_error`, and refreshed bridge-transfer (534/21), cctp (308/25) and host (1498/344) maps with re-judged new rows and clean `--diff`; I24d added PrepareTransfer to bridge-transfer, withdrew the old policy session/precheck gate and bare validation helpers, routed Host prepare only through the owner, and refreshed bridge-transfer (529/21) and host (1511/344) maps with re-judged new rows and clean `--diff`. I26d added the solana-cctp PlanBurn/PlanReceive/Compile/AssembleBurn/AssembleReceive operations, withdrew the bare SolanaCctpTask planning/compile/assembly entries and Host direct assembly calls, and refreshed solana-cctp (351/31), host (1483/344) and solana-tx (133/37) maps with re-judged new rows and clean `--diff`. Use `uv run --no-project --with tree-sitter --with tree-sitter-rust python <skill>/scripts/branch_map_rust.py <unit> --diff <unit>/AGENTS.md` to see the pending deltas; do not fabricate rows.

## Key contracts and task state-machine entries

- **ValidateAddress task owner**: `uniclaviger-component-wallet-binding` exposes `ValidateAddressSession`/`ValidateAddressInput`/`ValidateAddressOutcome`/`ValidateAddressRefusal` and the independent closed `validate_address_flow` machine (`Requested` + `Start` then the private public-address admission judgement to `Succeeded` or `Refused(InvalidAddress | SensitiveInput)`; explicit reject cells preserve `None` for illegal events). It is the sole address-validation entry: the private `classify_candidate` rule stays in the owner, Host sends only `Start` and passes the typed outcome with no second address judgement, and the original invalid/sensitive safe error code and fixed no-echo message are unchanged. The `ValidateAddressTask` descriptor was withdrawn from `task-contract`; Host task-order tracking keeps the `TaskKind::ValidateAddress` value only.
- **Bind task owner**: `uniclaviger-component-wallet-binding` exposes `BindingTaskSession`/`BindingTaskInput`/`BindingTaskOutcome` and the independent closed `bind_flow` machine (`Input` + `Start` -> `Validate` -> `Read` -> `Confirm` -> `Commit` -> `Reread`, typed terminals `Bound`, `Unchanged`, `Declined`, `InvalidInput`, `StaleRevision`, `WriteFailed`; every other cell is an explicit reject returning `None`). Rebind consent, same-address no-write, scope isolation, private `classify_bind_read` judgement and the revision-guarded conditional proposal live only in this owner; the Host sends only declared inputs and commits requested effects and keeps no `host_binding_flow` second machine, `binding_outcome_event` adapter or proposal/consent revalidation. The generic `BindingTask` descriptor and wallet-binding's `task-contract` dependency were withdrawn; Host task-order tracking keeps `TaskKind::BindingTask` only. The shared `BindingTaskRequest` branch is removed once Bind, View and Unbind each own their machine; `binding_flow` remains only as the frozen generic sequence fixture table with explicit rejects and no `open`.
- **View task owner**: `uniclaviger-component-wallet-binding` exposes `ViewBindingSession`/`ViewBindingInput`/`ViewBindingOutcome`/`ViewBindingStart` and the independent closed read-only `view_flow` machine (`Requested` + `Start` -> `Read` -> `Found` / `Unbound` / `SettingUnreadable`; explicit rejects return `None`, `open` is empty, and no write/commit permit exists). The private `classify_view_read` judgement and displayable report facts (scope, complete/error status, issues, original binding state/revision) live only in this owner; Host sends only the single Read permit (`ViewBindingOutcome::ReadRequired` -> `ReadBinding` -> `Read`) and projects the owner report with zero writes and no unbound/unreadable branch. Found, Unbound and SettingUnreadable outputs and original setting errors are unchanged; `view`/`show` commands perform zero writes.
- **Unbind task owner**: `uniclaviger-component-wallet-binding` exposes `UnbindBindingSession`/`UnbindBindingInput`/`UnbindBindingOutcome`/`UnbindBindingStart` and the independent closed `unbind_flow` machine (`Requested` + `Start` -> `Read` -> `(Commit)` -> `(Reread)`, typed terminals `Cleared`, `Unbound`, `Conflict`, `WriteFailed`; explicit rejects return `None`, `open` is empty). Only current-scope Clear and conditional-write failure handling (Conflict/Uncertain reread, NotSubmitted/read failure WriteFailed) live in this owner via the private `classify_unbind_read` judgement; Host sends declared Read/Store/Reread inputs through `HostTasks::unbind_binding`, commits the store effect and projects the owner report with no second unbind decision or reread branch. Cleared/Unbound/Conflict/WriteFailed outputs, CAS cleanup order and scope isolation are unchanged; the old `decide_binding`/`BindingIntent`/`BindingDecision` paths and Unbind branches of `BindingTaskRequest`/`binding_flow` are removed.
- **Form layer**: `machine!`/`data!` macros (`crates/kernel/form/src/lib.rs`); `validate_machine*` and `validate_data` return fixed `KernelError`; multiple events of one state may target the same state; non-terminal cells may be declared explicitly with `reject`/`ignore` (validator-checked, `State::step` still returns `None`, no self-loop) while legacy `open` declarations keep their semantics; `KernelError` distinguishes `MissingCell`, `UnreachableState`, `DuplicateTarget`, `RetargetedCell` (same cell re-targeted) and `TypeMismatch` (including untyped/undeclared rejection cells); compile-fail doctests cover missing cells, unreachable states, duplicate cells, same-cell re-targeting, untyped rejection, type mismatch, and out-of-bounds field visibility.
- **Position single reconcile semantics owner (I11a–I11f)**: attribution, same-account cross-source identity, key normalization, same-value merge, conflict detection/canonicalization, catalog/issue mapping and field/product/account/display-group applicability are answered once by `uniclaviger-component-position-reconcile` with the full reconciliation semantics (item 486 option A): F1 missing-unique-key synthetic raw key plus `MissingUniqueKey` issue and `raw_missing_keys` suppressing `UnknownProduct`; F2 vault/strategy underlying-borrow filtering; F3 silent foreign wallet/network observation and issue filtering; F4 complete catalog/issue mapping (unit mismatch `ContractViolation`, full `MissingReason` mapping, `WithdrawTicketUnlinked`/`WithdrawTicketExpired`, `UnknownProduct` wording); F5 record issue filtering and withdraw-ticket accounts matching ticket/reserve/vault with section grouping from `SourceMap`; F6 canonical conflict pair ordering/sort/dedup merging identical incoming+detected conflicts; F7 full-object `observation_sort_key` observation ordering. `ReconcileTask::attribute_dataset(dataset, field_catalog, source_map)` derives `AttributedDataset` from the same closed `reconcile_flow` session as `ReconcileTask::run`; the Host supplies the loaded `FieldCatalog` and `SourceMap` through `HostTasks::reconcile_positions`, records `TaskKind::ReconcilePositions`, and returns `AttributedDataset` through `QueryTaskInput::AcceptReconciled`; `QuerySession` requests reconcile after collection and after field supplementation. The query-only differences (explicit `OwnerMismatch` foreign issues, incoming issue order, query-only observation/conflict ordering, ticket-only account applicability, separate incoming+detected conflict copies, catalog problems separated from gap issues) and the `attribute_query_dataset`/`reconcile_attribution_flow` projections are deleted. `AttributedDataset` carries the single reconciled observations/conflicts/issues plus derived `AttributedFieldApplicability` (per-position group/fields/accounts, display-group sections/label/obligation facts, group-breaking codes); the retired `foreign_issues`, `observation_fields` and `unknown_product` fields are removed. Query `seal.rs` consumes the single issue set and applicability facts without a second catalog/conflict/missing-reason judgement (only section/account/missing-required-field gaps remain SealReport decisions); query output changes per the item 486 option A ruling and related test expectations are synced with non-conflicting assertions and all tests preserved. The `ReconcilePositionsTask` descriptor was withdrawn in I11a; `TaskKind::ReconcilePositions` remains for Host task-order tracking.
- **SealReport operation owner (I12)**: `uniclaviger-component-positions-query` exposes `SealReportSession`/`SealReportInput`/`SealReportOutcome`/`SealReportStart` and the independent closed `seal_report_flow` machine (`Requested` + `Start` -> `Reducing` -> `Complete` / `Partial` / `Error` / `InvalidEvidence`; explicit rejects and empty `open`, no permit). SealReport alone answers Complete/Partial/Error and InvalidEvidence; its private reduction owns coverage, empty-set evidence, query gaps (including missing required field facts), stable affected-item/position-subject ordering, error report sealing and reconcile-applicability validation (missing facts answer InvalidEvidence instead of panicking). The Host drives `QueryDispatch::Seal(SealRequest)` through `HostTasks::seal_report` and records `TaskKind::SealReport`, returning the typed answer through `QueryTaskInput::AcceptSealed`; `Report.status`, `Report.proven_empty_scope` and `Report.requires_retry` are sealed facts consumed by terminal projection and Host acceptance with no second empty/gap judgement. The shared `SealReportTask` descriptor was withdrawn while `TaskKind::SealReport` remains for Host task-order tracking; the loose `seal_dataset`/`assess_dataset`/`may_claim_no_positions`/`requires_retry` free functions are removed and existing complete-empty, partial, error, stable-ordering, text/JSON and mutation assertions are preserved.
- **FreezeTarget task owner**: `uniclaviger-component-positions-query` exposes `FreezeTargetSession`/`FreezeTargetInput`/`FreezeTargetOutcome`/`FreezeTargetStart` and the independent closed `freeze_target_flow` machine (`Requested` + `Start` -> `Classifying` -> `Target` / `Unbound` / `SettingError`; explicit rejects return `None`, `open` is empty, and no write/read permit exists). The private `classify_freeze_target` judgement fixes wallet, scope, binding revision, request id, read-start time and page version; a completed unbound/cleared binding is `Unbound` with its facts preserved, non-completed reads are `SettingError`, and a non-completed binding never becomes Unbound. The Host drives this single machine through `HostTasks::freeze_target` and passes the typed outcome into `QueryStart`; it never creates or refetches a target, and the query layer only maps the already-decided answer onto its flow (the old `create_query_target`/binding-result target re-judgement and the shared `CreateQueryTargetTask` descriptor are removed; `TaskKind::CreateQueryTarget` remains only for Host task-order tracking). A later binding change cannot alter the frozen target; out-of-order FreezeTarget input fails with `ContractViolation`, and cancellation/out-of-order query input never yields a complete report.
- **Portfolio ReadSections owner (I09a)**: `uniclaviger-portfolio` exposes the single closed `read_sections_flow` ReadSections task machine and `PortfolioTask` handle (`run` drives one GET for the eight sections; `CompleteEvidence`/`PartialEvidence`/`Failed` cover sections, partial and bad-shape outcomes while missing-section gaps remain in evidence). Every non-terminal cell is declared or explicitly rejected with empty `open`, preserving `None` for illegal events; one GET, translation, unsupported-network refusal and source-gap classification live only in this owner. The Host only adapts the neutral section requirement to `PortfolioReadRequest` and calls `HostTasks::collect_portfolio(PortfolioReadRequest)`; the shared `CollectPortfolioTask` descriptor was withdrawn in I09a (Host task-order tracking keeps `TaskKind::CollectPortfolio`), the Host duplicate non-mainnet/network refusal branch is deleted, and Host performs no section translation or field judgement. Original portfolio/contract/failure_injection/record_replay expected values are unchanged (portfolio 80 branch rows / 38 test rows, host 1433 / 337, task-contract 0 / 27).
- **Metrics ReadObligationPnl owner (I09b)**: `uniclaviger-metrics` exposes the closed `read_obligation_pnl_flow` ReadObligationPnl task machine (Get permit then `Fields`, `NotProvided`, `WrongUnit`, `UnknownPeriod`, `BadShape` or the existing named failure answers) and closes `metrics_read_flow` with explicit reject cells and empty `open`, preserving `None` for illegal events. Obligation PnL field selection, pricing period/unit checks, missing reasons and quality judgement stay private in the metrics owner; the Host only adapts the neutral field-supplement requirement to `MetricsReadRequest` and calls `HostTasks::collect_metrics(MetricsReadRequest)`. The shared `CollectMetricsTask` descriptor was withdrawn in I09b (Host task-order tracking keeps `TaskKind::CollectMetrics`), the Host direct `UnsupportedMetricsSource` lookup and duplicate non-mainnet translation branch are deleted, and original metrics/http_source/contract assertions are unchanged (metrics 87 branch rows / 67 test rows, host 1432 / 337, task-contract 0 / 27).
- **Metrics ReadVaultPnl owner (I09c)**: `uniclaviger-metrics` exposes the closed `read_vault_pnl_flow` ReadVaultPnl task machine (Get permit then `Fields`, `NotProvided`, `WrongUnit`, `UnknownPeriod`, `BadShape` or the existing named failure answers, with empty `open` and explicit reject cells preserving `None` for illegal events). Vault PnL field selection, pricing period/unit checks, missing reasons and quality judgement stay private in the metrics owner; the Host only adapts the neutral field-supplement requirement to `MetricsReadRequest` and calls `HostTasks::collect_metrics(MetricsReadRequest)` with no VaultPnl-specific judgement or duplicate translation. Original metrics/http_source/contract and Host acceptance assertions are unchanged; metrics table refreshed to 101 branch rows / 68 test rows while host remains 1432 / 337.
- **Metrics ReadVaultMetrics owner (I09d)**: `uniclaviger-metrics` exposes the closed `read_vault_metrics_flow` ReadVaultMetrics task machine (Get permit then `Fields`, `NotProvided`, `WrongUnit`, `UnknownPeriod`, `BadShape` or the existing named failure answers, with empty `open` and explicit reject cells preserving `None` for illegal events). Vault metrics field selection (`earn.apy`), pricing period/unit checks, missing reasons and quality judgement stay private in the metrics owner; the Host only adapts the neutral field-supplement requirement to `MetricsReadRequest` and calls `HostTasks::collect_metrics(MetricsReadRequest)` with no VaultMetrics-specific judgement or duplicate translation. Original metrics/http_source/contract and Host acceptance assertions are unchanged; metrics table refreshed to 115 branch rows / 69 test rows while host remains 1432 / 337.
- **Metrics ReadLiquidityPnl owner (I09e)**: `uniclaviger-metrics` exposes the closed `read_liquidity_pnl_flow` ReadLiquidityPnl task machine (Get permit then `Fields`, `NotProvided`, `WrongUnit`, `UnknownPeriod`, `BadShape` or the existing named failure answers, with empty `open` and explicit reject cells preserving `None` for illegal events). Liquidity PnL field selection (`liquidity.strategy_pnl`), pricing period/unit checks, missing reasons and quality judgement stay private in the metrics owner; the Host only adapts the neutral field-supplement requirement to `MetricsReadRequest` and calls `HostTasks::collect_metrics(MetricsReadRequest)` with no LiquidityPnl-specific judgement or duplicate translation. Original metrics/http_source/contract and Host acceptance assertions are unchanged; metrics table refreshed to 129 branch rows / 70 test rows while host remains 1432 / 337.
- **Metrics ReadStrategyMetrics owner (I09f)**: `uniclaviger-metrics` exposes the closed `read_strategy_metrics_flow` ReadStrategyMetrics task machine (Get permit then `Fields`, `NotProvided`, `WrongUnit`, `UnknownPeriod`, `BadShape` or the existing named failure answers, with empty `open` and explicit reject cells preserving `None` for illegal events). Strategy metrics field selection (`liquidity.yield_rate` and `liquidity.rewards_apy`), pricing period/unit checks, missing reasons and quality judgement stay private in the metrics owner; the Host only adapts the neutral field-supplement requirement to `MetricsReadRequest` and calls `HostTasks::collect_metrics(MetricsReadRequest)` with no StrategyMetrics-specific judgement or duplicate translation. Original metrics/http_source/contract and Host acceptance assertions are unchanged; the five supplement operations now each have their own closed machine, and the metrics table refreshed to 143 branch rows / 71 test rows while host remains 1432 / 337.
- **RPC ScanAccounts owner (I10a)**: `uniclaviger-rpc` exposes the closed `scan_accounts_flow` ScanAccounts page operation machine and `ScanAccountsTask`/`ScanAccountsRequest`/`ScanAccountsOutcome`/`ScanAccount`/`ScanAccountsError` (one `getProgramAccounts` page exchange answering page accounts, next cursor, context slot and minimum slot floor with complete or absent evidence and typed InvalidEndpoint/WrongNetwork/RateLimited/Truncated/DuplicateCursor/SlotMissing/SlotBelowFloor/other classifications; every non-terminal cell declared or explicitly rejected, empty `open`). The generic exchange no longer carries a duplicate `ProgramAccounts` path, report scan decoding is shared once, and the Host retry table owns retry versus stop for ScanAccounts outcomes. KLend scan is driven only through Host-forwarded read events (`KlendTask::start` -> `AccountScanQuery`, Host calls the source/ScanAccounts page operation and forwards `accept_scan_page(ScanPage)` until `finish`), deleting the plugin scan callback route and duplicate scan decoding while preserving cursor, slot, missing-page, truncation, precision and absence evidence; the rpc table refreshed to 343 branch rows / 67 test rows, klend to 81 / 123 and host to 1452 / 337.
- **RPC ReadAccount owner (I10b)**: `uniclaviger-rpc` exposes the closed `read_account_flow` ReadAccount operation machine and `ReadAccountTask`/`ReadAccountRequest`/`ReadAccountOutcome`/`ReadAccountError` (one `getAccountInfo` exchange answering account content or explicit absence with context slot and typed Complete/UnavailableTimeout/Refused/StoppedByBudget/Failed/Unsupported classification; every non-terminal cell declared or explicitly rejected, empty `open`). Missing accounts, malformed shapes, owner parsing and data-length boundaries keep their previous classifications; the Host retry table owns retry versus stop (transports/timeouts/server/HTTP-429 retry, malformed/JSON-RPC/shape failures stop). KLend reserve-account reads are driven only through Host-forwarded read events (`KlendTask::next_account_query` -> `AccountReadQuery`, Host forwards `accept_account(AccountResponse)` then `finish`), deleting the plugin account-source callback route and Host raw account field re-decoding while preserving cached read order, fields and fixed-point precision; the rpc table refreshed to 364 branches / 67 tests, klend to 100 / 123 and host to 1466 / 337.
- **RPC ReadBatch owner (I10c)**: `uniclaviger-rpc` exposes the closed `read_batch_flow` ReadBatch single-batch operation machine and `ReadBatchTask`/`ReadBatchRequest`/`ReadBatchOutcome`/`ReadBatchError` (one confirmed `getMultipleAccounts` exchange correlating one ordered `PositionBatchInput` demand with one response at minContextSlot=F=max(callerFloor,S,explorationHighSlot); preserves the same final B batch and retained S/F evidence, ordered accounts, explicit null absence and frozen data/batch limits, rejects out-of-order/short/extra arrays, missing/below-floor slots, malformed envelopes and interrupted/truncated responses with typed `ReadBatchResultClass`/`ReadBatchError`; every non-terminal cell declared or explicitly rejected, empty `open`). `PositionReadTask`'s single-batch step delegates to `ReadBatchTask`, deleting its duplicate batch wire/grouping/decode path; Host `HostPositionBatchSource` invokes `ReadBatchTask` directly under the Host retry table (`retry_read_batch`) over the same immutable endpoint/transport, with no callback inside the ReadBatch operation or plugin-to-plugin call, and the old `PositionBatchTask`/`position_batch_flow` path is removed; the rpc table refreshed to 480 branch rows / 69 test rows and host to 1474 / 337 while klend remains 100 / 123 (I13a then refreshes klend to 104 / 123 and host to 1469 / 339).
- **RPC CheckNetwork and ReadTransaction owners (I10d)**: `uniclaviger-rpc` exposes the closed `check_network_flow` CheckNetwork operation machine and `CheckNetworkTask`/`CheckNetworkRequest`/`CheckNetworkOutcome`/`CheckNetworkError` (one `getGenesisHash` exchange answering mainnet genesis hash or typed InvalidEndpoint/WrongNetwork/transport/HTTP/JSON-RPC/GenesisHashInvalid/NetworkMismatch failure, preserving the observed hash on mismatch; every non-terminal cell explicitly rejected, empty `open`) and the closed `read_transaction_flow` ReadTransaction operation machine and `ReadTransactionTask`/`ReadTransactionRequest`/`ReadTransactionOutcome`/`ReadTransaction`/`ReadTransactionInstruction`/`ReadTransactionError` (one `getTransaction` exchange decoding slot/failure flag/account keys/instruction indices, explicit absent-result Complete and typed metadata/message/malformed failures; empty `open`, no transaction construction or side effect). `PositionReadTask` uses CheckNetwork as its only network/query decode entry, Host `HostPositionReader::genesis_hash` uses `CheckNetworkTask` under the new `retry_check_network` table with no raw JSON-RPC decode/error guessing, and Host bridge `solana_transaction_candidates` uses `ReadTransactionTask` over `solana_read_transport` with no hand JSON parsing while preserving all bridge error mappings; KLend layout/fixed decoding remains only in KLend, original vendor_vectors/record_replay expectations are unchanged, and the rpc table refreshed to 505 branch rows / 73 test rows while host is 1459 / 337 and klend 100 / 123; I13a then moves the final B read to KLend `ReadSnapshotTask` and refreshes host to 1469 / 339 and klend to 104 / 123.
- **KLend ReadSnapshot final B read owner (I13a)**: `uniclaviger-klend` exposes `ReadSnapshotTask`/`ReadSnapshotStep` and the private event-driven `SnapshotReadSession` owning the single `PositionBatchInput` demand, same-batch Clock (`SysvarC1ock`), slot floor, explicit absence evidence, wrong-owner and old-price rejection, selection verification and bounded one-round refetch; the Host `KlendPlannerAdapter` forwards each typed `SnapshotReadStep::Batch` event to the single `rpc` `ReadBatchTask`/`read_batch_flow` path under the Host `retry_read_batch` table and feeds the typed answer back until `Done`. The old `KlendBatchSource` final-batch callback, `PositionPlannerTask::read_observed` delegation, private `read_observed_snapshot` path and `PositionPlannerPort::read_position_snapshot` default fallback are deleted; `PositionPlannerPort::read_position_snapshot` is a required Host adapter method, the `ReadPositionBatchTask` descriptor is withdrawn while `TaskKind::ReadPositionBatch` remains for Host task-order tracking, `ReadPositionSnapshotTask`/`TaskKind::ReadPositionSnapshot` remain, and `scope_decode_flow` closes `open` with explicit reject cells preserving `None` for illegal events. Original position_batch, position_oracle, scope and position_scope_* assertions are preserved (klend 104 branch rows / 123 test rows, scope 44 / 14, host 1469 / 339, task-contract 0 / 27).
- **KLend DescribePrices price-demand owner (I13b)**: `uniclaviger-klend` exposes `DescribePricesTask::describe_prices(&PositionRequest, &PositionSnapshot) -> PositionTaskResult<PriceDemand>` as the single price-demand operation; `uniclaviger-data::oracle::PriceDemand` replaces `OracleWork` with the same `NoExternalDecode` and `DecodeScopePrices(OracleDecodeInput)` variants, `DescribePositionOraclesTask`/`TaskKind::DescribePositionOracles` are renamed `DescribePricesTask`/`TaskKind::DescribePrices` (descriptor output `PositionTaskResult<PriceDemand>`), and the old `PositionPlannerTask::describe_position_oracles` method is removed. Single-segment spot/TWAP feed-role demand and all price-demand validation remain private in KLend; the Scope decoder only decodes the specified batch B, requested feed views/indices and keeps its original rejection branches unchanged. The Host `PositionPlannerPort::describe_prices` and `decode_scope_prices` are required methods with no fabricated `NoExternalDecode`/decode-failure defaults; `KlendPlannerAdapter` forwards to `DescribePricesTask` and Scope `DecodeScopePricesTask`, scripted test planners declare explicit answers, and the real T29/replay Scope decode assertions are preserved (klend 116 branch rows / 123 test rows, scope 44 / 14, host 1476 / 340, task-contract 0 / 27, data/shared 918 / 100).
- **Scope DecodePrices price-evidence owner (I13c)**: `uniclaviger-scope` remains the sole decoder of the specified final batch B feed views, requested spot/TWAP indices and time evidence; `OracleFacts` carries an in-memory, serde-skipped decoder evidence digest (`with_decoder_evidence`/`decoder_evidence_matches`) over network, batch slot, observed feed identity/owner/executable/raw bytes/indices and decoded facts. KLend `position_oracle` no longer re-decodes owner/length/discriminator or `40 + 56*index` entry bytes; it packages the checked demand and compares typed facts against the same binding, preserving forged/swapped/unbound rejection while prefix/Pyth/Switchboard/stale refusal branches stay unchanged. Host production sources carry no duplicate Scope layout decode (structural scans in scope/klend/host tests); original `position_scope_*` replay assertions remain unchanged.
- **KLend DepositCollateral / PlanDeposit owner (I14a)**: `uniclaviger-component-write-transaction` exposes the closed `deposit_collateral_flow`/`DepositCollateralSession` operation answering the typed deposit intent (`DepositIntent`: requested liquidity, `LiquidityBaseUnits` unit, create-new allowance, collateral increment, resulting collateral and source balance after), `InsufficientAmount`, `InvalidTarget` and post-deposit risk admission (moved `check_post_deposit_invariants` with NetValueRemainingTooSmall/WorseLtvBlocked). KLend `PlanDeposit` computes protocol quantities and the evidenced plan only, attaches in-memory `DepositCollateralFacts` to `PlannedPosition`, and no longer duplicates risk/min-net/source-short admission; `PositionTask::plan_planned` requires those facts for a deposit plan and rejects through the DepositCollateral operation before compile/simulate. The `PlanKlendDepositCollateralTask` descriptor was withdrawn while `TaskKind::PlanKlendDepositCollateral` remains for Host tracking; original InsufficientAmount, InvalidTarget, risk, quote, flat-min-net and fixture assertions are preserved.
- **KLend WithdrawCollateral / PlanWithdrawal owner (I14b)**: `uniclaviger-component-write-transaction` exposes the closed `withdraw_collateral_flow`/`WithdrawCollateralSession` operation answering the typed withdrawal intent (`WithdrawIntent`: explicit collateral or `--all`, actual collateral, floor-converted expected liquidity), `InsufficientCollateral` (mapped to `InsufficientAmount`), max-LTV withdrawal `LimitExceeded` (`WithdrawWouldViolateHealth`), `InvalidTarget` and post-withdraw risk admission (`NetValueRemainingTooSmall`, moved `check_post_withdraw_invariants` with `LiabilitiesBiggerThanAssets`/`WorseLtvThanUnhealthyLtv`). KLend `PlanWithdrawal` computes protocol quantities, limits, quote, risk and the evidenced plan only, attaches in-memory `WithdrawCollateralFacts` to `PlannedPosition`, and no longer duplicates max-withdraw/min-net/post-withdraw-invariant admission; `PositionTask::plan_planned` requires those facts for a withdraw plan and rejects through the WithdrawCollateral operation before compile/simulate. The `PlanKlendWithdrawCollateralTask` descriptor and unused observed withdraw wrapper were withdrawn while `TaskKind::PlanKlendWithdrawCollateral` remains for Host tracking; original withdraw amounts, `--all`, floor, limits, risk, quote and fixture assertions are preserved.
- **KLend Repay / PlanRepayment owner (I14c)**: `uniclaviger-component-write-transaction` exposes the closed `repay_flow`/`RepaySession` operation answering the typed repayment result (`RepaymentIntent`: requested cap, debt-before/settled/base/penalty/actual debit, remaining debt, closes-borrow flag and wallet liquidity before/after), `NoDebt`, `DebitExceeded` (`RepayCapExceeded`), `ExceedsDebt` (`RepayExceedsDebt`), `InsufficientAmount` source balance, `InvalidIntent`/`InvalidTarget` and post-repay risk admission (`NetValueRemainingTooSmall`, `WorseLtvBlocked`, moved `check_post_repay_invariants`). KLend `PlanRepayment` computes protocol settlement, early-repay penalty, risk quantities, quote and the evidenced plan only, attaches in-memory `RepayFacts` to `PlannedPosition`, and no longer duplicates no-debt/overpay/debit-exceeded/source-short/post-repay-invariant admission; `PositionTask::plan_planned` requires those facts for a repay plan and rejects through the Repay operation before compile/simulate. The unused observed repay wrapper is withdrawn; original repay amounts, cap, `NoDebt`, `RepayExceedsDebt`, `RepayCapExceeded`, penalty, risk, quote and position_repay/position_core/position_risk/position_replay assertions are preserved.
- **KLend Borrow / PlanBorrow owner (I14d)**: `uniclaviger-component-write-transaction` exposes the closed `borrow_flow`/`BorrowSession` operation answering the typed borrow result (`BorrowIntent`: requested/gross net receipt with origination/protocol/referral fee split, existing collateral and new borrow target), `MissingPosition`, `RiskExceeded` (`BorrowLimitExceeded`, `NetValueRemainingTooSmall`, `WorseLtvThanUnhealthyLtv`, `LiabilitiesBiggerThanAssets`, `ObligationCollateralEmpty`) and `InvalidIntent`/`InvalidTarget` (net amount domain, `BorrowTooSmall`, quote `BoundsExceeded`). KLend `PlanBorrow` computes protocol quantities, fee split, reserve limits, risk values, quote and the evidenced plan only, attaches in-memory `BorrowFacts` to `PlannedPosition`, defers missing collateral to the owner and no longer duplicates allowed-borrow-value/post-borrow-invariant/quote-bound admission; `PositionTask::plan_planned` requires those facts for a borrow plan and rejects through the Borrow operation before compile/simulate. The unused observed borrow wrapper is withdrawn; original borrow fees, net/gross amounts, risk, `no_collateral`, `no_empty_borrow_slot`, `over_allowed_value`, `over_unhealthy_ltv`, `fee_rate_100_percent`, `net_1_fee_too_small` and position_borrow/position_core/position_risk/position_replay assertions are preserved.
- **Exact admission policy owner (I15a)**: `uniclaviger-component-write-transaction` exposes the closed `assess_plan_flow`/`AssessPlanSession` operation answering the exact Scope execution allowlist (full literal Btu8835 market, 5rvXF reserve, 3t4JZcue feed, index 13, TWAP-disabled single-segment chain, same-batch feed owner/length/discriminator/non-executable traits, no Pyth/Switchboard/Farm), `ExecutionEligible`/`SimulationOnly` usage and the single `InputRejected` UnsupportedConfiguration/Pyth-mismatch cell. KLend only returns `PlanAdmissionEvidence`/configuration facts through `describe_plan_admission` and source evidence ceilings from `plan_position_input`; `position_scope_policy.rs` is deleted. Host `PositionPlannerPort` has no legacy `plan_position` or default `plan_position_input` fallback, `PositionTask::plan_ready`/`plan_result`/`plan_planned_result` ExecuteAllowed self-fill paths are deleted, and `KlendPlannerAdapter` drives AssessPlan before KLend planning, rebuilding the admitted `PlannedPosition` with the owner usage. T46 missing evidence/bare input cannot get execution authority, the UnsupportedConfiguration negatives land on the one AssessPlan input-rejection cell, and the Pyth positive remains executable.
- **Stale admission and evidence owner (I15b)**: the single private stale-admission rule (`admit_stale_obligation`/`admit_stale_reserve`/`admit_stale_warehouse` in `klend::collateral::position_farm`) answers obligation, target and non-target single-segment Scope stale admission for the observed `ReadSnapshot`/selection paths and the legacy direct paths; `position_farm.rs` is compiled under `collateral` and production no longer carries duplicate stale checks in snapshot or direct planning. KLend keeps stale refresh evidence and the explicit current-round B new-price/old-price/same-slot-None/Missing-TWAP rejection, with no old price flag fill and no same-slot rollback; non-Scope/Pyth stale stays rejected with the original codes, and every admitted stale/Farm path stays `SimulationOnly` except the reviewed stale-only allowlist. `PlanAdmissionEvidence` and `AssessPlanFacts` split the extension evidence into `stale_refresh_active` and `farm_active`; write-transaction `AssessPlan` derives the extension usage/ceiling from those facts (deleting the summary `extension_active` field), while Host only maps the evidence. Original stale cases, old-price rejection, missing evidence/bare input refusal and SimulationOnly/reject branches remain unchanged.
- **Farm evidence and sync policy owner (I15c)**: KLend's private `klend::collateral::position_farm` single Farm admission/sync rule (`admit_farm_configuration`/`admit_target_farm_configuration`/`admit_reserve_farm_configuration`/`farm_sync_enabled`/`farm_operation_requirement`) answers V2 delegated collateral Farm sync, target debt Farm rejection, no Init and no standalone/debt Farm admission across observed snapshot verification, legacy direct paths, V2 Farm metas and T24 expectation derivation; duplicate Farm configuration checks in snapshot, deposit, borrow, metas and T24 are deleted and the historical first-rejection order/codes are preserved. `farm_active` is the single Farm evidence fact in `PlanAdmissionEvidence`/`AssessPlanFacts` (raw per-Farm fields and the duplicate allowlist guard are removed), while T24 readback/stake-diff validation stays in KLend `position_core`, write-transaction `AssessPlan` owns the usage ceiling, and Host only maps typed evidence. Original Farm sync/rejection branches, T24 receipts and `SimulationOnly`/execute zero-effect assertions remain unchanged.
- **CompilePosition operation owner (I16a)**: `uniclaviger-solana-tx` exposes the single closed `compile_position_flow`/`CompilePositionTask` operation entry with `CompilePositionInput` (`Transaction(CompileRequest)` for the full legacy/v0/ALT envelope and `Position(PositionPlan, String)` for the v2 position plan), `CompilePositionOutcome` and `CompileResultClass`; it compiles legacy/v0/ALT messages, enforces the unique payer/signer rules and fixed KLend/ComputeBudget/ATA program allowlist (never bridge CCTP programs), applies the 1,232-byte signed transaction bound (1,232 passes, 1,233 rejects), and closes every non-terminal cell with explicit rejects and empty `open`. The duplicate `compile_task` wrapper, the `TransactionCompiler`/`PositionTransactionCompiler` dual entry types and the `CompileTransactionTask`/`CompilePositionPlanTask` task-contract descriptors are withdrawn; Host records `TaskKind::CompilePositionPlan` directly and consumes the single compile outcome, `solana-tx` drops its task-contract dependency, and all original `position_codec`/`vectors` expectations and allowed-program/main-instruction counts remain unchanged.
- **VerifyFrozen/DecodeMessage/DecodeTransaction operation owners (I16f)**: `uniclaviger-solana-tx` exposes the single closed local verification/freeze operation `verify_frozen_flow`/`VerifyFrozenTask` with `VerifyFrozenInput::Assemble(AssembleRequest)` (explicit confirmed fee payer/signer key) and `VerifyFrozenInput::Position(UnsignedMessage, SignatureBytes)` (v2 v0 message with derived unique payer/signer), plus the single closed decode operations `decode_message_flow`/`DecodeMessageTask` and `decode_transaction_flow`/`DecodeTransactionTask` (`DecodeTransactionInput::Bytes(DecodeRequest)` or `Encoded { encoded, lookup_tables }`), each with explicit reject cells and empty `open`. Both VerifyFrozen inputs route through one private `verify_and_freeze` strict Ed25519 verification and envelope freeze so wrong public key, wrong bytes, wrong signature, extra signers, legacy/non-v0, trailing/truncated bytes and 1,233-byte envelopes never produce a broadcastable transaction while 1,232 bytes passes; decode preserves canonical short-vector, trailing-byte, lookup-table, allowlist and size rejection without signing. The dual `TransactionAssembler`/`TransactionDecoder` entries and old `assemble_flow`/`decode_flow` machines are withdrawn, Host local verification uses only `VerifyFrozenTask`, and original `position_codec`/`vectors` expectations and complete-envelope/size/short-vector/trailing/signature-order assertions remain unchanged.
- **Position confirmation field contract and production authorization source (I17a)**: write-transaction `position_digest` owns the private `PositionConfirmationBinding` covering the frozen plan fields, confirmation purpose (domain plus action/unit) and authorization policy binding (policy version, fee/rent bounds, transaction size, TTL, nonce and issue/expiry window) in the existing wire field order; `PositionPreview::build`/`PositionTask` consume that binding and simulation-only or preview-store-failure paths still return no digest/expiry. `PositionPolicyDecision` is deleted and data `PositionMode` no longer exposes derived `is_execute`/`confirmation_digest` helpers (callers match the frozen enum), while the Host authorization wiring keeps `production_d1_b` as the sole reviewed source (the alternate `reviewed_d1_b` constructor is removed). `position_confirmation_flow` and `position_execution_flow` close `open` with explicit reject cells preserving `None` for illegal events; original field-mutation digest vectors, preview/wire/output fixtures and runtime assertions remain unchanged.
- **Position confirmation canonical encoding and digest domain owner (I17b)**: write-transaction `position_digest` is the single owner of the fixed `kamino-write-confirmation/v2` domain, canonical field order, length/number/optional-marker encoding, nonce/time fields and SHA-256 digest derivation/verification; the data `POSITION_CONFIRMATION_DOMAIN` constant is removed and the `PositionConfirmationBinding`/`payload_matches_digest` helpers are the one construction/verification path used by `PositionPreview::build` and `PositionTask` (replan rebuilds and stored-record checks no longer compute a second digest path). Data keeps only the frozen digest value with lowercase 64-hex serialization and case-insensitive fixed-width hex parsing; fixed `position-digest`/`position-wire`/`position-output` vectors and all zero-effect/unauthorized assertions remain unchanged.
- **Position confirmation execution-authorization window owner (I17c)**: write-transaction `position_digest`'s private `PositionConfirmationWindow` is the single owner of the fixed 300,000 ms execution-authorization window and validity judgement: `expiry_for` adds the fixed TTL, `validate` rejects negative/overflowing issue times and expiry != `issued_at + 300000`, and `state_at` is the one clock comparison (`now < issued_at` is `ClockRegressed`; `now >= expires_at` is `Expired`; 299,999 ms is `Valid`). `PositionConfirmationBinding` and `PositionTask` consume that window (`PositionTask` caches the validated window after original-preview load) while each entry keeps its original `now` parameter/time point; duplicate expiry arithmetic in `simulation_ready`, stored-record expiry/clock comparisons in `original_record_error`/`resimulation_ready`/`clock_window_error` and the duplicate policy TTL check in `validate_plan` are removed. Original 299,999/300,000 ms, later-than-expiry and clock-regression rejections remain `NeedsPreview`/`ConfirmationExpired` with zero signature and broadcast effects, and Host runtime time sampling points are unchanged.
- **Position execution admission and one-time claim owner (I17d)**: write-transaction `position_execution_flow` is the single task machine answering ExecutePosition admission, one-time claim, post-sign irreversibility and replan refusal: `AdmissionDenied => Refused` refuses an unauthorized execute before `LoadOriginal`, `IdentityVerified` is the only predecessor of `ClaimAcquired => Claimed`, only pre-sign blockhash changes return `ReadyToSign`/`IdentityVerified` to `Replan`, and post-signature states have no edge back to replan, claim or sign. The separate `position_policy_flow`/`PositionPolicySession`/`PositionPolicyDecision`/`PositionPolicyEvent`/`PositionPolicyOutcome` path, cached policy decision, `identity_checked` flag, external claim `accepted` boolean (`claim_result` consumes the typed claimed record and validates Claimed state/timestamp/digest/revision) and external `locally_verified` boolean are deleted; `PositionTask::check_limits`/`validate_measured_limits` are the single limit helper entries. Host `production_d1_b` remains the sole reviewed authorization source, `HostTasks::position_execution_authority(&self)` is immutable, the duplicate per-port `require_authorized` gate is removed in favour of an optional execution capability only on `production_d1_b`, and closed/offline/live runners still refuse every execution port with `ExecutionDisabled` and zero effect. Original replan, unauthorized, 299999/300000 TTL-expiry, one-claim and zero-effect assertions remain unchanged.
- **ReadBlockhash operation owner (I16b)**: `uniclaviger-tx-submit` exposes the single closed `read_blockhash_flow`/`ReadBlockhashTask` operation (`ReadBlockhashRequest { min_context_slot: Option<Slot> }`, `ReadBlockhashOutcome` terminal `Blockhash`/`ContextTooOld`/`ChainFailed`, retaining the unchanged `TxSubmitResultClass`/`TxSubmitError` classification) performing one mainnet `getLatestBlockhash` exchange; `Some(0)` is refused locally with zero requests, `None` keeps the bridge request free of `minContextSlot`, and a response context below `Some(floor)` terminates `ContextTooOld`. The duplicate default-context entries `TxSubmitTask::get_latest_blockhash`, `PositionRpcTask::get_latest_blockhash`, `PositionRpcTask::get_latest_blockhash_at` and the `latest_blockhash_params_with_floor` wrapper are removed; position compile and bridge burn/receive consume only the typed owner outcome (no Host option/error guessing), `tx_submit_flow` remains for the other operations, and original `position_rpc` floor/wrong-network/truncation classifications remain unchanged.
- **QuoteFee and QuoteRent operation owners (I16c)**: `uniclaviger-tx-submit` exposes the two single closed operations `quote_fee_flow`/`QuoteFeeTask` and `quote_rent_flow`/`QuoteRentTask` (`QuoteFeeRequest`/`QuoteRentRequest` carry the explicit optional context floor and optional lamport bound, `QuoteFeeOutcome`/`QuoteRentOutcome` terminal `Fee`/`Rent`, `ContextTooOld` or `PreflightRejected`, retaining the unchanged `TxSubmitResultClass`/`TxSubmitError` classification). The original 5,000 lamport fee limit and 10,000,000 lamport rent limit values stay applied by the position request constructors (`QuoteFeeRequest::position`/`QuoteRentRequest::position`) while bridge/raw quote callers use the unbounded constructors; `Some(0)` context floors and zero rent bytes are refused locally with zero requests and a response below the floor terminates `ContextTooOld`. The duplicate `TxSubmitTask` raw quote methods, `PositionRpcTask` quote methods and `fee_for_message_params_with_floor`/old rent parser are removed, Host position simulation consumes only `into_position_result` (removing Host `map_tx_error` guessing), and the shared `QuotePositionFeeTask`/`QuotePositionRentTask` task-contract descriptors are withdrawn while `TaskKind::QuotePositionFee`/`TaskKind::QuotePositionRent` remain for Host task-order tracking.
- **Simulate operation owner (I16d)**: `uniclaviger-tx-submit` exposes the single closed `simulate_flow`/`SimulateTask` operation (`SimulateRequest` carries the exact message, bound digest, optional required post accounts and explicit optional `min_context_slot`; `SimulateOutcome` terminal `Receipt`, `ContextTooOld`, `ProgramRejected` or `ChainFailed`, retaining the unchanged `TxSubmitResultClass`/`TxSubmitError` classification and bounded `SimulationDiagnostic`). The complete zero-placeholder unsigned envelope, single `simulateTransaction` exchange, receipt account diffs (including created/closed post accounts and explicit floor context checks) and original program/chain failure classifications remain unchanged; passed receipts carry the bound `SimulationReceipt`, failed simulations terminate `ProgramRejected` with the unchanged write error and units, response context below the floor terminates `ContextTooOld`, and local/transport/HTTP/JSON/malformed failures terminate `ChainFailed`. The duplicate `TxSubmitTask::simulate_transaction`/`simulate_transaction_detailed`, `PositionRpcTask` simulation methods and `SimulationCallOutcome` are removed; Host position simulation computes the explicit floor through `PositionRpcTask::latest_context_floor` and consumes `into_position_result` (no Host error guessing), bridge burn/receive consume the same typed outcome preserving the original failure mappings and diagnostics, and the shared `SimulateTransactionTask`/`SimulatePositionTransactionTask` task-contract descriptors are withdrawn while `TaskKind::SimulateTransaction`/`TaskKind::SimulatePositionTransaction` remain for Host task-order tracking; `tx_submit_flow` remains for the other operations.

- **Simulation post-account and readback operation owners (I16e)**: `uniclaviger-klend` exposes the public `DescribePostAccountsTask::describe_post_accounts(&PositionPlan, &PositionSnapshot, Option<Slot>, Slot) -> PositionTaskResult<PostAccountsDemand>` and `ValidateSimulationTask::validate_simulation(&PositionPlan, &PositionSnapshot, Option<Slot>, Slot, &SimulationReceipt) -> PositionTaskResult<SimulationReceipt>` operations with private closed `describe_post_accounts_flow`/`validate_simulation_flow` machines (empty `open`, explicit reject cells). `PostAccountsDemand` answers the newest context floor and required before snapshots; validation keeps the complete T24 and Farm readback (created/closed lifecycle, before/after state, signed stake/total delta and every original rejection code). The old `PositionPlannerTask::build_simulation_evidence`/`validate_simulation_evidence` and public `SimulationEvidence` wrappers are removed, Host `PositionPlannerPort::describe_post_accounts`/`validate_simulation` are required methods with no default fallback, Host uses the demand floor for fee and simulation (tx-submit `PositionRpcTask::latest_context_floor` removed), and Host compile consumes `CompilePositionOutcome::into_position_result` plus owner `TransactionError::write_error_code` instead of Host SafeError guessing (`map_safe_error`/`failure_from_safe_error` deleted, `into_position_process_result` withdrawn). Original position_core/position_replay assertions remain unchanged.
- **Neutral query requirement and reply owner (I08b)**: `uniclaviger-component-positions-query` exposes `QueryDispatch::Sections(SectionRequirement)` with neutral `SectionKind`, `QueryPlan.sections`, and neutral `QueryReply`/`ReplyKind` (sections/accounts/fields/other); `TaskKind` and the `Portfolio` noun do not enter the component contract (public surface test forbids them). The query owner alone maps replies to the pending requirement and frozen target, rejecting or ignoring wrong-request, stale, duplicate, late and post-cancel replies without a second effect; the Host only maps the neutral section requirement to the section-source read request and feeds the neutral reply event, with no reply `TaskKind` field judgement or former `QueryDispatch::Portfolio` dispatch branch, preserving all original acceptance and query assertions (76 branch rows / 42 test rows in positions-query, 1429 / 337 in host).
- **Neutral field-supplement requirement and reply owner (I08c)**: `uniclaviger-component-positions-query` exposes `QueryDispatch::Fields(FieldSupplementRequirement)` with neutral `FieldSupplementGroup`, `RequiredField`, `QueryPlan.required_fields` and `ReplyKind::Fields`; the five field-supplement demand classes are emitted by the query owner as neutral per-key/pricing groups and the `Metrics`/`Metric` noun no longer enters the component contract (public surface test forbids `Metrics`/`Metric` alongside `Portfolio`/`TaskKind`). The query owner alone groups missing fields by explicit pricing and correlates fields replies by subject key against the frozen target and outstanding requirement, rejecting wrong-request, stale, duplicate, late and post-cancel replies without a second effect; the Host only adapts neutral groups to the field-source read request and feeds the neutral fields reply event, deleting the former `QueryDispatch::Metrics` dispatch branch, while original field applicability stays with reconcile. The positions-query `query_flow` closes every non-terminal cell with explicit rejects and empty `open`, preserving `None` for illegal events (82 branch rows / 42 test rows in positions-query, 1429 / 337 in host).
- **Neutral account-evidence requirement and reply owner (I08d)**: `uniclaviger-component-positions-query` exposes `QueryDispatch::AccountEvidence(AccountEvidenceRequirement)` with a neutral frozen target and `program_id` plus `QueryPlan.account_program_id` replacing `QueryDispatch::Klend(KlendReadRequest)` and `klend_program_id`; the account scan requirement is emitted by the query owner and account-evidence replies correlate against the pending requirement and frozen target, preserving out-of-order reply acceptance and never turning absent account evidence into an empty position list. The Host only maps the neutral account-evidence requirement to the direct account-scan read request and feeds the neutral accounts reply event, deleting the former `QueryDispatch::Klend` dispatch branch, and the `klend` noun no longer enters the component contract (public surface test forbids it alongside `Portfolio`/`Metrics`/`TaskKind`); all original acceptance and query assertions are preserved (82 branch rows / 42 test rows in positions-query, 1429 / 337 in host).
- **Query closeout, reply correlation and cancellation owner (I08e)**: `uniclaviger-component-positions-query` owns the single reply correlation path in its private query session: source-origin validation, expected neutral kind, frozen target, duplicate and per-key supplement correlation, supplement closeout sealing and cancellation semantics all live only there, preserving ignored stale/duplicate/late replies, no report on cancel, and out-of-order/contract rejections. The Host sends only declared typed `QueryTaskInput` events (including `ObserveIntruder`) and consumes only typed `QueryTaskOutcome` classes through `query_outcome_event`, with the former separate `query_task_intruder` side-channel deleted; no Host reply/supplement/cancel judgement or direct query session call remains (84 branch rows / 42 test rows in positions-query, 1434 / 337 in host).
- **FreezeTarget task owner**: `uniclaviger-component-positions-query` exposes `FreezeTargetSession`/`FreezeTargetInput`/`FreezeTargetOutcome`/`FreezeTargetStart` and the independent closed `freeze_target_flow` machine (`Requested` + `Start` -> `Classifying` -> `Target` / `Unbound` / `SettingError`; explicit rejects return `None`, `open` is empty, and no write/read permit exists). The private `classify_freeze_target` judgement fixes wallet, scope, binding revision, request id, read-start time and page version; a completed unbound/cleared binding is `Unbound` with its facts preserved, non-completed reads are `SettingError`, and a non-completed binding never becomes Unbound. The Host drives this single machine through `HostTasks::freeze_target` and passes the typed outcome into `QueryStart`; it never creates or refetches a target, and the query layer only maps the already-decided answer onto its flow (the old `create_query_target`/binding-result target re-judgement and the shared `CreateQueryTargetTask` descriptor are removed; `TaskKind::CreateQueryTarget` remains only for Host task-order tracking). A later binding change cannot alter the frozen target; out-of-order FreezeTarget input fails with `ContractViolation`, and cancellation/out-of-order query input never yields a complete report.
- **ResolveWallet task owner**: `uniclaviger-component-wallet-binding` exposes `ResolveWalletSession`/`ResolveWalletInput`/`ResolveWalletOutcome`/`ResolveWalletStart` and the independent closed `resolve_wallet_flow` machine (`Requested` + `Start` -> `Classifying`; an explicit wallet is a pure `Select` with no Read permit -> `Selected`, otherwise one `Read` permit -> `Selected`/`Unbound`/`SettingUnreadable`; explicit rejects return `None`, `open` is empty, and no write/commit permit exists). The private `judge_explicit_wallet` explicit-priority judgement and `classify_resolve_wallet_read` bound/unbound/setting-unreadable judgement live only in this owner: an explicit wallet never reads or writes back the binding, unbound/setting errors keep the original position/query refusals, and the Host drives only this one machine for position and query resolution through `run_resolve_wallet` with no scattered explicit-wallet branch or second judgement. Query target freezing is owned only by positions-query FreezeTarget.
- **ConfirmRebind terminal owner**: `uniclaviger-terminal` exposes `ConfirmRebindTask`/`ConfirmRebindOutcome` and the independent closed `confirm_rebind_flow` operation machine (`Requested` + `Start` -> `Prompting` -> `Reading` -> `Deciding`, with typed terminal answers `Yes`, `No`, `Cancelled`, `InvalidInput`, `Failed`; every other cell is an explicit reject returning `None`). The one prompt shows only the verified old/new addresses and scope and the one answer read maps yes/y to Confirmed, no/n to Cancelled and every other answer or end-of-input to Unconfirmed, preserving the original `ConfirmationOutcome` results and fixed failures; the terminal task is the single confirmation entry and the private answer judgement stays in the terminal module. The Host receives only the answer through `HostTasks::confirm_rebind` with no task descriptor, direct input read or confirmation re-judgement; the `ConfirmRebindTask` shared descriptor was withdrawn in I06b while `TaskKind::ConfirmRebind` remains for Host task-order tracking; the disabled v1 TTY write-confirmation executable task (`WriteConfirmationInputTask`), its `write_confirmation_input_flow` public machine and Host `HostIo::confirm_write` runner branch were deleted in I20a, and I20b removed the unused TTY interactive capability (`TerminalIo::is_interactive`) while leaving only a non-executable historical input machine and private historical answer rule, so the v1 TTY confirmation path is unreachable and not restored; I20c deleted the old v1 write preview/report projection entries (`WritePreviewProjectionTask`/`WriteReportProjectionTask`) and production render path, withdrew the `ProjectWriteOutputTask` descriptor, and left the original v1 text/JSON vector assertions on crate-private test-only historical pure render rules, while terminal keeps only current output projections and signer v1/legacy transaction decoding stay untouched; I20d removes the root `historical_write_confirmation_flow` re-export (the non-executable table stays only under `task`).
- **Positions catalog static resource adapter**: `uniclaviger-store` owns the sole decoding of the five embedded `contracts/positions/*.json` files through five closed machines (`load_versions_flow`, `load_field_catalog_flow`, `load_decimals_flow`, `load_sources_flow`, `load_semantics_flow`) with explicit reject cells, empty `open` and typed `Versions`/`Fields`/`Decimals`/`Sources`/`Units` or `InvalidCatalog`/`VersionMismatch` answers; `uniclaviger-data::positions` keeps only pure DTO shapes and neutral version constants with no `load_*`, cached global getters or lookup methods. The Host loads these catalogs through the tasks and passes neutral versions/values into `QueryStart`, reconciliation, metrics and portfolio; field applicability stays in reconcile. The five catalog files remain byte-identical read-only inputs.
- **ReadBinding store owner**: `uniclaviger-store` exposes `StoreReadTask` (the sole external read entry), the typed `StoreReadOutcome`/`ReadBindingOutcome` and the closed `read_binding_flow` machine (`Requested` + `Start` -> `Locking` -> `Reading` -> `Validating` ending in `Completed`/`Corrupt`/`InvalidVersion`/`Insecure`/`Unavailable`, with explicit rejects and no `open` states). The store alone performs the in-lock read using an existing scope lock without creating files, checks the config version and private-file invariants, and classifies absent, corrupt, invalid-version, insecure and unreadable settings; both read and conditional-write flows consume that same classification. Host sends one ReadBinding effect through `HostTasks::read_binding(Scope) -> StoreReadOutcome` per owner permit and carries the typed result into the binding/query inputs without a second classification; the shared `ReadBindingTask` descriptor is withdrawn and Host task-order tracking keeps `TaskKind::ReadBinding` only. Terminal's `address_input_flow` owns the single closed read-input machine (one prompt, one read, redacted candidate or fixed failure; the obsolete validation branch was removed).
- **CommitBinding store owner**: `uniclaviger-store` exposes `StoreWriteTask` (the sole external conditional-write entry), the typed `StoreTaskOutcome`/`CommitBindingOutcome` and the closed `commit_binding_flow` machine (`Requested` + `Start` -> `Locking` -> `LockedCompareWrite` -> optional `Encoding` -> `WritingTemp` -> `Replacing` -> `Verifying`, with terminal answers `Committed`, `Corrupt`, `Insecure`, `RevisionConflict`, `NotSubmitted`, `Uncertain`, explicit reject cells and no `open` states). The store alone performs the cross-process lock, in-lock setting read/version compare, no-op/conflict detection, temp-file write, atomic replacement or cleared marker, directory sync and post-write verification in the original cleanup order; every failure preserves the existing bytes and reports the original `StoreWriteResult` failure mapping. Host sends one CommitBinding effect through `HostTasks::store_binding(ConditionalWriteProposal) -> StoreTaskOutcome` per owner proposal without a task descriptor, proposal re-decision or old result adapter; the shared `StoreBindingTask` descriptor is withdrawn and Host task-order tracking keeps `TaskKind::StoreBinding` only.
- **CreatePositionPreview store owner (I18a)**: `uniclaviger-store` exposes the single closed `create_position_preview_flow`/`CreatePositionPreviewTask` create-only operation (`Create` -> `Created`/`Exists`/`RevisionConflict`/`IllegalTransition`, empty `open`) with typed `CreatePositionPreviewOutcome`; the locked create keeps the unchanged `position-previews/v2` directory, 0700/0600 permissions, exclusive lock, initial-revision and immutable-field conditions, atomic create + fsync + readback verification, and original `ProcessResult` error classification/messages. Host `host/position.rs` sends one create effect per `StorePreview` requirement through this operation with `Revision::INITIAL` and the sampled `run.now`, recording `TaskKind::PreviewStore` once, and the generic `PreviewStoreTask::run`/`create` substitute write paths are removed while claim/record-signature/outcome entries remain for the later I18 slices. Original preview_store/position_execute/position_flow business assertions and zero-effect branches are preserved.
- **LoadPositionPreview store owner (I18b)**: `uniclaviger-store` exposes the single closed `load_position_preview_flow`/`LoadPositionPreviewTask` load operation (`Read` -> `Loaded`/`Missing`/`BadVersion`/`IllegalTransition`, empty `open`) with typed `LoadPositionPreviewOutcome` and `LoadPositionPreviewReason` (`Expired`/`BackwardsClock`/`Corrupt`/`Insecure`/`Unreadable`); the locked read keeps the unchanged `position-previews/v2` directory, 0700/0600 permissions, symlink/owner checks, version/digest validation, expiry reclaim except retained unknown signatures, and original safe-error classification/messages. Host `host/tasks/execution.rs` maps the typed outcome and reason to `PreviewUnavailable`/`ConfirmationExpired` with no `error.message` text search; the old `PreviewStoreTask::load` entry is removed while original corrupt/version/symlink/missing/expiry/reopen cases and zero-effect branches are preserved.
- **ClaimPositionPreview store owner (I18c)**: `uniclaviger-store` exposes the single closed `claim_position_preview_flow`/`ClaimPositionPreviewTask` compare-claim operation (`CompareClaim` -> `Claimed`/`ExpiredAtClaim`/`RevisionConflict`/`IllegalTransition`, empty `open`) with typed `ClaimPositionPreviewOutcome`; the locked CAS claim keeps the unchanged `position-previews/v2` namespace, exclusive lock, expiry/backwards/clock-order admission, immutable-field/revision checks, single-winner cross-process claim and original safe-error classification/messages. Host `host/tasks/execution.rs` consumes the typed outcome and maps `ExpiredAtClaim` to `ConfirmationExpired` and `RevisionConflict`/`IllegalTransition` to `PreviewConsumed` with no `error.message` text search (the old `map_claim_error` is removed); the old `PreviewStoreTask::claim` entry is removed while original repeated-claim, expiry, CAS-conflict, concurrent single-winner and pre-sign zero-signature assertions remain unchanged.
- **RecordPositionSignature store owner (I18d)**: `uniclaviger-store` exposes the single closed `record_position_signature_flow`/`RecordPositionSignatureTask` compare-append operation (`CompareAppend` -> `Recorded`/`RevisionConflict`/`IllegalTransition`, empty `open`) with typed `RecordPositionSignatureOutcome`; one locked compare-append CAS appends `SignedVerified`/`Frozen`/`Submitted` at the Host-injected time while preserving the record's immutable fields, exact signature consistency across later stages, revision CAS, clock order and original safe-error classification, with the shared immutable-field rebuild deleting duplicated record construction. Host `host/tasks/execution.rs` consumes the typed outcome (`Recorded` adopts the record; `RevisionConflict`/`IllegalTransition` map through the unchanged error code) while preserving the frozen-transaction signature check, record-failure `freeze_failed` path, post-sign block-height recheck and zero-broadcast assertions; the old `PreviewStoreTask::record_signature` entry is removed and the terminal `outcome` entry was replaced by I18e.
- **ClosePositionPreview store owner (I18e)**: `uniclaviger-store` exposes the single closed `close_position_preview_flow`/`ClosePositionPreviewTask` compare-close operation (`CompareClose` -> `Closed`/`RevisionConflict`/`IllegalTransition`, empty `open`) with typed `ClosePositionPreviewOutcome`; one locked compare-close CAS records terminal `Confirmed`/`Failed`/`Unknown` outcomes at the Host-injected time while preserving the record's immutable fields, the signature requirement for `Confirmed`, queryable signature retention for `Failed`/`Unknown`, revision CAS, clock order, terminal-state history and original safe-error classification. The shared private `rebuild_record` covers create/claim/record/close; Host `host/tasks/execution.rs` consumes the typed outcome (`Closed` adopts the record; `RevisionConflict`/`IllegalTransition` leave the stored record unchanged) while preserving the frozen-to-submitted update, broadcast/status outcome recording, record-failure branch and post-sign-expiry zero-send behavior. The store `PreviewStoreTask` wrapper, its generic `apply_proposed`/`outcome` substitute write path and the duplicated `ApplyError::into_process_result` mapping are removed while original preview_store/position_execute/position_flow close, cleanup, history-retention and zero-effect assertions remain unchanged.
- **signer-client v1 codec/binding operations (I21a)**: `uniclaviger-signer-client` exposes the four closed v1 sign codec/binding operations `prepare_request_flow`/`PrepareRequestTask` (BoundRequest/Rejected, `PrepareRequestInput::{Message,Validate}`, encoded request `Frame`), `decode_request_flow`/`DecodeRequestTask` (Request or BadVersion/BadFrame/BindingMismatch), `encode_reply_flow`/`EncodeReplyTask` (Frame or BadFrame over `SignReply::{Identity,Signed,Error}`) and `validate_reply_flow`/`ValidateReplyTask` (Matched or BadVersion/BadFrame/BindingMismatch over identity/signed/error replies with request-id/digest/expected-public-key/identity binding), each with explicit reject cells and empty `open`. The bare `prepare_sign_request`, its `PrepareSignRequestTask` wrapper and task-contract descriptor (keeping only `TaskKind::PrepareSignRequest`), duplicate Host identity protocol/scheme/network validation, and the forwarding-only `SignerClientPort` wrapper are deleted in the same slice; Host execution calls only `PrepareRequestTask`, `HostTasks::position_signer_request` takes `TaskKind`, and `host/bridge.rs` implements `BridgeSignerPort` directly on `SignerClient` plus the explicit `UnavailableSignerPort` for zero-contact simulate/no-socket paths. v1 GetIdentity/SignMessage interaction, wrong-request, missing-socket and response-disconnect-no-resign behavior plus CLI no-control shape are unchanged.
- **signer-client v2 codec/binding operations and Signer Host dependency edge (I21b)**: `uniclaviger-signer-client` exposes the four closed v2 operations `encode_request_v2_flow`/`EncodeRequestV2Task` (`Frame`/`BadFrame`/`Rejected` over validated `SignerRequestV2`), `decode_request_v2_flow`/`DecodeRequestV2Task` (`Request`/`BadVersion`/`Rejected(SignerProtocolError)`), `encode_reply_v2_flow`/`EncodeReplyV2Task` (`Frame`/`BadFrame` over `SignerResponseV2`) and `validate_reply_v2_flow`/`ValidateReplyV2Task` (`Matched`/`BadVersion`/`BadFrame`/`Rejected` over identity/signed/allocation/sign-event/retire expectations with slot/expected-identity/capability/chain/digest binding), plus public sign frame constants; each closes `open` with explicit reject cells. The Signer Host `Cargo.toml` makes `uniclaviger-signer-client` a formal `[dependencies]` edge (no longer dev-only), and `host/signer/src/server.rs` routes its v1 and v2 sign payload codec only through those signer-client operations, deleting the duplicate `WireSignMessageRequest`/`SignerRequestV2Wire`/`decode_request_v2`/`write_sign_response_v2`/sign-kind mappings; control protocol constants/framing and control `slot_tag` stay local to Signer Host and never enter the CLI. Host `bridge_write.rs` derives v2 slot/scheme/capability from `signer_chain(...).key_slot()` instead of repeating literal identity/slot mappings, and `identity_matches_step` keeps only the Host unlock/address check while signer-client owns slot/expected-identity/capability/chains reply validation; `SignerClientPort` stays withdrawn and `host/bridge.rs` implements `BridgeSignerPort` directly on `SignerClient`. CLI-facing sources remain control-free (`compile_fail`/boundary tests cover control absence, formal S dependency and no duplicate sign codec); Cargo.lock keeps the existing signer-client package edge and offline workspace check is green.
- **PositionDelivery owner (I19a)**: the Host runtime `execution.rs` `PositionDelivery` table is the single owner of position delivery judgement and runtime scheduling budget: broadcast `Accepted`/`Duplicate`/ambiguous/contradictory handling, `Processed` query-only, `Absent` with remaining runtime resend budget sending the exact frozen bytes once through the single-shot `PositionRpcTask::send_frozen_transaction` adapter, contradictory-signature no-resend, and terminal `Confirmed`/`Failed`/`Rejected`/`Unknown` with local signature retention. The old `signature_status` inner loop, `execution::resend`/`HostTasks::position_resend` independent resend port, component `MAX_SAME_BYTES_RESENDS`/`resend_attempts` counter and `ResendFrozenTransaction` path, and plugin `PositionRpcTask` `FrozenSubmission`/`resends`/`MAX_RESENDS`/`resend_frozen_transaction`/`check_position_signature_status` classification are deleted in the same slice; limits and counters live only in Host runtime (`MAX_STATUS_ATTEMPTS=3`, `MAX_SAME_BYTES_RESENDS=2`, `PositionDelivery` budget/status queries) and the component `position_execution_flow` closes without `ResendSameBytes`. Host `HostTasks::position_delivery` drives the table over the frozen signature; original 0/1/2 resend sequences, third refusal, different-bytes zero-request, `processed` no-resend, contradictory-signature no-resend, single wire assertions in plugin tests and original zero-effect/preview-outcome assertions remain unchanged, with docs/AGENTS/maps refreshed in I19a.
- **PositionDelivery pre-sign rebuild budget owner (I19b)**: the Host runtime `execution.rs` `PositionDelivery` table also owns the pre-sign blockhash-change rebuild budget (`MAX_PRE_SIGN_REBUILDS=2`, shrinkable via `with_pre_sign_rebuild_limit`, `has_pre_sign_rebuild_budget`/`take_pre_sign_rebuild_sequence`, `pre_sign_rebuild_authorized`), so the rebuild counter exists only in runtime and no new formal rebuild path is added. The write-transaction component `PositionTask` has no `pre_sign_rebuilds`/`MAX_PRE_SIGN_REBUILDS` field or constant; `blockhash_changed_before_sign(rebuild_authorized)` only consumes the runtime budget fact and preserves the declared `BlockhashChangedBeforeSign => Replan`/`PlanPosition` event plus the unchanged `NeedsPreview`/`BoundsExceeded` zero-signature refusal and post-sign rejection. Original event/no-signature/no-RPC assertions and `P/tx-submit` single-shot boundaries remain unchanged, and docs/AGENTS/maps are refreshed in I19b.
- **Signer serve startup and resource-stack operation machine (I22a)**: `uniclaviger-host-signer` drives `serve` through the closed `serve_flow`/`SignerServeSession` machine (`Requested` -> `Validating` -> `Hardening` -> `PreparingDirectories` -> `Probing` -> `BindingSignSocket` -> `BindingControlSocket` -> `Serving`, releasing through `ReleasingFailed`/`ReleasingStopped` to `Failed`/`Stopped`) and the `ServiceResourceStack` registers each created socket endpoint in initialization order and releases in reverse order on failure or shutdown; `SignerEngine::new_validated` consumes the already validated config while `SignerEngine::new` keeps validation for direct construction. Startup openssl-signer operations are the closed `probe_flow`/`ProbeTask`, `harden_flow`/`HardenTask` and `inspect_key_flow`/`InspectKeyTask` machines, withdrawing the old bare `probe_openssl`/`probe_openssl_with`/`probe_openssl_with_algorithms`/`harden_process`/`key_file_snapshot` functions and `*_task` wrappers while preserving the original startup order, ready line, permissions, peer UID, cooldown, key-change and SIGTERM behavior. `uniclaviger-component-write-transaction` adds the pure `match_identity_flow`/`MatchIdentityTask`, `authorize_signature_flow`/`AuthorizeSignatureTask` and `authorize_event_use_flow`/`AuthorizeEventUseTask` authorization operations (`Matched`/`Permitted`/`PermittedOnce` and named refusals) whose public facts contain only public identity, purpose, request digest and public event binding (no private material, socket or I/O; private judgement helpers stay in the owner).
- **Signer unlock operation machine (I22b)**: `uniclaviger-host-signer` exposes the single `unlock_flow`/`UnlockTask` unlock entry (`Requested` -> `VerifyingKey` -> `Installing`; `Unlocked`/`Rejected`/`Unavailable`, closed with explicit reject cells and empty `open`): it selects the slot, rejects a missing slot as `Unavailable`/`UnsupportedCapability`, consumes the runtime `CooldownEffective` event while the 5-attempt/30s cooldown is active (runtime owns failure count/deadline), returns the already-unlocked public slot identity without re-decrypting, and otherwise calls the openssl-signer closed `unlock_primary_flow`/`UnlockPrimaryTask` or `unlock_secondary_flow`/`UnlockSecondaryTask` provider operations to inspect/read the key file, decrypt and verify identity, install or reject, and return the installed public slot identity once without recomputation. `openssl-signer/control.rs` owns the closed `request_unlock_flow`/`RequestUnlockTask` protected-input operation (tty/fd reading moved out of Signer Host `host_internal.rs`; legacy v1 default Solana or explicit v2 slot channel) and the single `unlock_command` CLI entry drives it; control handlers no longer call engine unlock methods directly. The old engine `unlock`/`unlock_slot`, server `unlock_slot_command`/`send_unlock`, direct control-handler bypass, bare openssl-signer `unlock_key`/`unlock_evm_key` functions and `unlock_key_task`/`unlock_evm_key_task` wrappers are deleted; slot state transitions use the declared `signer_unlock_flow` events and the single `configured_public_identity` builder replaces recomputed lock/identity mapping. Original tty/fd, key-file owner/0600/non-symlink, identity-mismatch refusal, failure count/cooldown, passphrase zeroize, no auto retry, v1 single-slot and v2 explicit-slot assertions remain unchanged.
- **Signer status operation machine (I22d)**: `uniclaviger-host-signer` exposes the single closed `status_flow`/`StatusTask` status query operation (`Requested` -> `Resolving`; `Status(SignerSlotIdentity)`/`Unavailable`/`Rejected(WriteErrorCode)`, explicit reject cells and empty `open`) borrowing `SignerEngine` immutably so status cannot obtain secrets or sign. Legacy v1 selects the default single Solana slot and v2 carries an explicit slot; a missing slot stops through `Unavailable`/`UnsupportedCapability` and an unsupported provider stops with the original provider error code. The old public `SignerEngine::is_locked`/`slot_state` recomputation, v1 `ControlResponse::Status { locked }` mapping, `SlotControlResponse`, `status_slot_command` and the dual `run_status` response branches are deleted; control handlers call `StatusTask` once and the single `status_command(control_socket, slot: Option<SignerKeySlot>)` entry returns typed `StatusCommandOutcome::{Legacy, Slot, Error}` with unchanged public fields, errors and no secrets/signing.
- **Signer AllocateEvent operation machine (I23a)**: `uniclaviger-host-signer` exposes the single closed `allocate_event_flow`/`AllocateEventTask` allocation entry (`Allocated(SignerEventAccountAllocation)`/`Rejected(SignerProtocolError)`, explicit reject cells, empty `open`) validating the sign channel, v2 frame/request version, Solana burn step/chain/capability purpose and configured Solana main slot before generating one one-time in-memory Ed25519 event key through openssl-signer `GenerateEventKeyTask` and a runtime-issued handle through `RuntimeHandles::allocate_event_account_handle`/`GenerateHandleTask`, binding transfer id/burn step/Solana chain/public key/handle/300000 ms and registering the capability only in Signer Host memory. It never signs, never requires or authorizes main-slot unlock state, and receives no public key-object operations; the old public `SignerEngine::allocate_event_account` entry, bare openssl-signer `generate_event_account_key`/`random_event_account_handle` functions and public `EphemeralEventKey::public_key`/`wipe` methods are withdrawn. Server routes v2 AllocateEventAccount only through `AllocateEventTask`, signer-client owns the private `allocate_event_account_flow` one-exchange client flow, and CLI Host `bridge_write.rs` consumes only the signer-client validated allocation (no duplicate CLI capability state copy or binding revalidation) while keeping allocation owned once by the frozen plan. Original wrong-purpose/missing-slot refusals, allocation-is-not-signing, key-drop-on-failure order, secret-free audit, event-account restart forgetfulness and bridge execute assertions remain unchanged.
- **Signer SignEvent operation machine (I23b)**: `uniclaviger-host-signer` exposes the single closed `sign_event_flow`/`SignEventTask` event-signing entry (`Signed(SignerEventAccountSignature)`/`Rejected(SignerProtocolError)`, explicit reject cells and empty `open`): it validates the sign channel, v2 frame/request version and exact message digest, resolves the handle and checks complete public binding, purpose, bound digest, expiry and one-time lifecycle through write-transaction `AuthorizeEventUseTask`, makes exactly one openssl-signer `SignEventTask` provider call, verifies locally, wipes the key and audits in original order; used, expired, retired and wrong-transfer handles produce no new signature and never promote the capability to a resident slot. The old public `SignerEngine::sign_event_account` entry and bare `sign_event_account_message` provider helper are withdrawn, server routes v2 SignEventAccountDigest only through `SignEventTask`, signer-client adds private `sign_event_account_flow` (no retry/re-sign), and CLI Host removes duplicate event-sign reply binding revalidation while keeping the single plan-owned allocation; original event-account and bridge-execute/signer-socket assertions remain unchanged.
- **Signer RetireEvent operation machine (I23c)**: `uniclaviger-host-signer` exposes the single closed `retire_event_flow`/`RetireEventTask` event-retirement/cleanup entry (`Retired(SignerEventAccountRetirement)`/`Expired`/`ServiceEnded`/`Rejected(SignerProtocolError)`, explicit reject cells and empty `open`): explicit protocol retirement validates sign channel, v2 frame/request version, request version, handle, complete binding and state, wipes any remaining key with the original `wiped_on_retire` audit, marks the capability `Retired`, accepts idempotent repeat retirement and refuses expired/unknown/mismatched requests with the original errors/audits; fixed-TTL expiry cleanup (`Expire`, from `tick`) and service-end cleanup (`ServiceEnd`, from `LockTask::AllConfigured`) run through the same operation preserving the original wipe/audit order. The old public `SignerEngine::retire_event_account`, `tick_event_accounts` and `wipe_event_accounts_for_process_end` entries are withdrawn, server routes v2 RetireEventAccount only through `RetireEventTask`, signer-client adds private `retire_event_account_flow` (one exchange, no retry), CLI Host keeps no capability state copy and only retires on definite pre-broadcast burn rejection (unknown delivery retains the capability), event-account rent is not reclaimed (display/manual guidance only), and original event-account/bridge-execute/signer-socket assertions remain unchanged.
- **Signer sign operation machines (I22e)**: `uniclaviger-host-signer` exposes the four closed sign operations `get_identity_v1_flow`/`GetIdentityV1Task`, `sign_message_v1_flow`/`SignMessageV1Task`, `get_identity_v2_flow`/`GetIdentityV2Task` and `sign_message_v2_flow`/`SignMessageV2Task` with explicit reject cells and empty `open`. Each validates the sign channel (`SignChannel::SignSocket`), frame/request version, explicit slot/expected identity/scheme/chain/capability and exact content/purpose/digest through write-transaction `MatchIdentityTask`/`AuthorizeSignatureTask`, checks slot availability and cached key presence, then makes exactly one openssl-signer `SignMessageTask`/`SignDigestTask` provider call and returns the typed response with audit; refusal or reply disconnect never re-signs. Server sign handlers route only through these tasks, the old public `SignerEngine::identity`/`identity_v2`/`slot_identity`/`identity_for_request`/`sign`/`sign_v2` entries and openssl-signer raw key signing methods/bare `sign_message`/`sign_evm_digest` functions are withdrawn, and signer-client owns private one-exchange client flows for the four operations without changing its public surface. Dual-slot isolation, exact digest, expected identity, single provider call, mlock/zeroize, secret-free audit and all original engine/e2e/event-account/key_store/evm_key behavior remain unchanged.
- **Signer lock operation machine (I22c)**: `uniclaviger-host-signer` exposes the single `lock_flow`/`LockTask` lock entry (`Requested` -> `Clearing` -> `Updating`; `Locked`/`Unavailable`, closed with explicit reject cells and empty `open`): `LockTask` clears the selected slot cached key through the openssl-signer closed `destroy_key_flow`/`DestroyKeyTask` provider operation (typed `DestroyKeyInput::{Primary, Secondary}`), clears slot timestamps, applies the reason-appropriate `signer_unlock_flow` lock event and `locked` audit, and returns the locked public slot identity once for explicit lock. It covers explicit control lock (v1 Solana or v2 explicit slot), idle 300 s timeout, key-file inode/mtime/size change and process-end `AllConfigured` (locks every configured slot and wipes unspent event-account keys in the existing order); a missing EVM slot rejects as `Unavailable`/`UnsupportedCapability` before touching state. The old engine `lock`/`lock_slot`/`lock_all`, `lock_runtime`/`tick_runtime` lock helpers, `engine.lock*` control bypass and `lock_slot_command` are deleted; control handlers call `LockTask` once and write the typed locked identity directly, `tick` triggers `LockTask` on key-file change or idle timeout, and `lock_command` is the single CLI lock entry with typed `LockCommandOutcome`. Original idle/key-file/SIGTERM/SIGINT timing, dual-slot isolation, key cleanup, audit order, no auto retry and v1/v2 behavior remain unchanged.
- **Bridge ListRoutes operation (I24a)**: `uniclaviger-component-bridge-transfer` exposes the single closed `list_routes_flow`/`ListRoutesTask` operation (`ListRoutesInput::{All, Route}`, typed `ListRoutesOutcome::{Routes([BridgeRoute; 4]), UnsupportedRoute}`, explicit reject cells and empty `open`) whose private judgement owns the four bidirectional native-USDC routes, product direction policy and unsupported-route refusal. `uniclaviger-cctp` provides only CCTP protocol constants/native-USDC assets/amount-fee checks with no second route table (`CctpRouteOutcome`/`CctpProtocolTask::route`/`constants::route_result` removed; `cctp_quote_flow` no longer checks routes); `uniclaviger-data::bridge::BridgeRoute` now records only the two chains with no construction allowlist policy, and the four bare `validate_quote`/`validate_fee_bound`/`check_measured_fee`/`validate_preview_time` root re-exports are removed (functions stay crate-private inside the owner). Host `bridge_read` drives `ListRoutesTask` for quote/route/status route permission (the prepared-quote check moved to `PrepareTransferTask` in I24d); terminal keeps only its same-chain/cross-family syntax gate; original four-route/refusal assertions and `cctp_quote`/`bridge_flow`/`bridge_modes` cases remain unchanged.
- **Bridge CheckProtocolAmount operation (I24b)**: `uniclaviger-component-bridge-transfer` exposes the closed `check_protocol_amount_flow`/`CheckProtocolAmountTask` operation (`CheckProtocolAmountInput::{AmountText, Amount, Terms}`, `CheckProtocolAmountOutcome` with checked/refused facts, error code and missing reasons, explicit reject cells and empty `open`) owning 0 < amount <= 10,000,000, at most six decimal places and explicit amount/fee-bound pair refusals (`CheckProtocolAmountInput::Quote` was withdrawn in I24c because quote bounds have the single QuoteTransfer owner). `uniclaviger-cctp` no longer exposes `CctpAmountOutcome`/`CctpProtocolTask::check_amount` or quote bound fields/error codes. `uniclaviger-data::bridge` `BridgeQuote::new` records owner-supplied explicit `max_debit`/`min_received` without deriving or validating fee-bound/limit/protocol-fee policy, and record/preview constructors no longer check fee bound; Host quote/source paths consume the owner operations, `validate_fee_bound`/precheck/digest checks delegate to it, and original zero/negative/over-precision/>10M/fee-bound-equality-or-greater/max-debit/Fast-capacity cases remain preserved.
- **Bridge QuoteTransfer operation (I24c)**: `uniclaviger-component-bridge-transfer` exposes the closed `quote_transfer_flow`/`QuoteTransferTask` operation with `QuoteTransferInput` Terms facts, `QuoteTransferCosts` Host-observed cost facts, `QuoteTransferStep::{NeedsCosts, Complete}`, `QuoteTransferOutcome` terminal states `Quote`/`WithUnknownCosts`/`InvalidAmount`/`FeeExceeded`/`CapacityInsufficient`, named `QuoteTransferFailure` and checked quote fields (`protocol_fee_base_units`, `fee_bound`, `max_debit_base_units`, `min_received_base_units`, `net_received_base_units`, costs, missing reasons, alternatives, re-quote flag), explicit reject cells and empty `open`. It is the single owner of Standard/Fast mode policy, the standard zero protocol fee, Fast allowance capacity refusal, quote fee-cap/fee-bound/maximum-debit/minimum-received policy and explicit unknown-cost answers without zero filling. `uniclaviger-cctp` `CctpQuoteTask::quote` now calculates only protocol fee terms from `{amount, fee_bps}` (`Terms`/`FeeUnknown`/`InvalidFee`, preserving unknown reason and never zero filling), removes `CctpQuoteResultClass`, quote-policy error codes (`ProtocolFeeUnknown`, `FastAllowanceInsufficient`) and Standard/fast-allowance/unknown-outcome policy; Host `bridge_read` asks cctp only for terms, drives QuoteTransfer Terms then Costs (gathering EVM/Solana cost facts only after accepted terms), maps named owner failures mechanically to the unchanged Host errors, and removes the old `cctp_error` helper; original Standard/Fast/default, standard fee, Fast capacity/unknown allowance, unknown protocol fee/native cost and fixture assertions are preserved.
- **Bridge PrepareTransfer operation (I24d)**: `uniclaviger-component-bridge-transfer` exposes the closed Recipient→Quote→(Allowance) `prepare_transfer_flow`/`PrepareTransferTask` operation (`PrepareRecipientFact`, `PrepareTransferQuoteFact`, `PrepareTransferAllowanceFact`, `PrepareTransferStep::{NeedsQuote, NeedsAllowance, Complete}`, `PrepareTransferOutcome` terminal `Ready`/`ApprovalNeeded`/`Gaps`/`MissingRecipient`/`InvalidQuote`, exact `PrepareTransferApproval` recommendation and explicit gaps; explicit reject cells and empty `open`). It is the single owner of prepare precondition/quote validation, missing recipient/ATA refusal preserving the original error, exact quote ceiling/protocol-fee checks, and explicit unknown quote/allowance gaps without zero filling; EVM-source `Required` carries the exact spender/amount recommendation with no approve effect and `NotRequired`/`NotApplicable` with no gaps answer `Ready`. The old `BridgePolicySession`/`BridgePrecheckRequest`/`bridge_policy_flow` gate and the bare `validate_quote`/`validate_fee_bound`/`check_measured_fee`/`validate_preview_time` helpers are removed (measured-fee and preview-window checks stay private to the write-step task); Host `bridge_read` `prepare_command_report` drives only the owner permits and projects the typed outcome to the unchanged prepare report with zero approve/signer/send effects, while `bridge_write.rs` drops its no-op precheck construction. Original missing recipient/ATA, unknown cost, exact approval recommendation and zero-effect assertions remain preserved.
- **EVM ReadAllowance and DecideApproval operations (I25a)**: `uniclaviger-evm` exposes the closed `read_allowance_flow`/`ReadAllowanceTask` single profile-bound `eth_call` allowance exchange operation and the closed `decide_approval_flow`/`DecideApprovalTask` operation (`DecideApprovalInput` source/owner/spender/required/current, typed `DecideApprovalOutcome::{Skip, ExactAmount, UnsupportedSource, WrongSpender}`, explicit reject cells and empty `open`). DecideApproval alone validates the EVM source and designated CCTP spender and decides whether the observed allowance skips approval or requires exactly this step's amount; infinite approval and automatic revoke remain unrepresentable, residual allowance reporting stays guidance-only, and the bare `classify_allowance`/`decode_allowance_result` root exports are withdrawn (`decode_allowance_result` remains crate-private). Host prepare/approve/burn drive only these operations through `read_allowance_task` and `retry_evm` (shared by `EvmOutcome` and `ReadAllowanceOutcome`) with no Host allowance re-judgement, preserving original prepare allowance facts, `approve_skipped`, `ApprovalRequired`, spender error mapping and zero-effect ordering.
- **EVM VerifyNetwork, ReadNonce, ReadFeeQuote and EstimateGas operations (I25b)**: `uniclaviger-evm` exposes the closed `verify_network_flow`/`VerifyNetworkTask`, `read_nonce_flow`/`ReadNonceTask`, `read_fee_quote_flow`/`ReadFeeQuoteTask` and `estimate_gas_flow`/`EstimateGasTask` operations with typed outcomes (`Network`/`Nonce`/`Fee`/`Estimate` or `WrongNetwork`/`RateLimited`/`Unavailable`/`Refused`/`Malformed`/`Failed`), explicit reject cells and empty `open`. EIP-1559 `maxFeePerGas = 2 * baseFee + priorityFee` headroom and `EvmFeeBound` gas-limit/max-total checks remain in `nonce_gas.rs`; `EvmFeeQuote::checked_base_fee` owns the single base-fee refusal, `EvmFeeQuote::estimated_total_fee_wei` owns the checked total-fee estimate, the old `EvmTask` verify/nonce/fee/estimate methods, `from_gas_price` and `EvmFeeBound::from_quote` are withdrawn, and Host `bridge_read`/`bridge_write` drive only these operations through `EvmOutcomeInfo`/`EvmResultOutcome` with no Host fee arithmetic or hand-guessed fallbacks, preserving original wrong-chain, rate-limit, nonce, fee-bound and zero-effect assertions.
- **EVM ABI/calldata operations (I25c)**: `uniclaviger-evm` exposes the closed `validate_asset_flow`/`ValidateAssetTask`, `validate_spender_flow`/`ValidateSpenderTask`, `build_approval_flow`/`BuildApprovalTask`, `build_burn_flow`/`BuildBurnTask`, `build_receive_flow`/`BuildReceiveTask`, `validate_call_flow`/`ValidateCallTask` and `decode_abi_bytes_flow`/`DecodeAbiBytesTask` operations with explicit reject cells and empty `open`. ABI selectors, exact approval/burn/receive call construction, native USDC address/asset/token validation, designated-spender validation and forbidden-call rejection are answered only by these evm operations; the bare selector/build/validator exports and Host `decode_abi_bytes` are withdrawn, the Host drives only the typed operations through BuildApproval/BuildBurn/BuildReceive/ValidateAsset/ValidateSpender/DecodeAbiBytes and keeps no manual ABI decoding or bare codec import, and original fixed-selector, USDC.e/fake-token, wrong-spender, forbidden-call, encoding-vector and zero-effect assertions remain unchanged.
- **EVM local signature verification and freeze operations (I25f)**: `uniclaviger-evm` exposes the closed `verify_signature_flow`/`VerifySignatureTask` operation (`VerifySignatureInput` expected public key, expected signer role address, signing digest and 65-byte signature; `VerifySignatureOutcome` Verified/InvalidSignature; explicit reject cells and empty `open`) owning local secp256k1 ECDSA signature verification and signer-role check, with malformed v/r/s, off-curve key, high-S, wrong digest and wrong role address all rejecting InvalidSignature. Host `bridge_write` calls only `VerifySignatureTask` for local signature verification and `VerifyAndFreezeTask` for profile-chain/allowed-call frozen bytes/hash; Host `bridge.rs` deletes the handwritten `verify_evm_signature` verifier and its `U256` arithmetic, wrong signature still returns `invalid_signature` with zero broadcast, wrong chain/content produces no broadcastable frozen artifact, and original wrong-signature/rejection assertions remain unchanged.
- **EVM receipt/event operations (I25e)**: `uniclaviger-evm` exposes the closed `extract_deposit_flow`/`ExtractDepositTask`, `extract_burn_flow`/`ExtractBurnTask`, `extract_receive_flow`/`ExtractReceiveTask`, `extract_burn_candidates_flow`/`ExtractBurnCandidatesTask`, `extract_approval_flow`/`ExtractApprovalTask`, `parse_receipt_flow`/`ParseReceiptTask` and `read_receipt_flow`/`ReadReceiptTask` operations with explicit reject cells and empty `open`. Event extraction (original EventMismatch/EventNotFound/MultipleEvents/ReceiptReverted branches), strict receipt parsing (ReceiptNotFound/MalformedResponse), profile-bound receipt reading with hash-match verification, multi-candidate MessageSent scanning and native-USDC Approval extraction live only in these operations; the bare `parse_receipt`/`extract_burn_message`/`extract_deposit_for_burn`/`extract_receive_event` root exports and `EvmTask::transaction_receipt` are withdrawn, Host bridge read/write consume only the typed operations with no manual receipt JSON/log scanning or duplicate validation, and original evm_receipt vectors, error classifications and zero-effect assertions remain unchanged.
- **EVM transaction codec operations (I25d)**: `uniclaviger-evm` exposes the closed `encode_transaction_flow`/`EncodeTransactionTask` (checked EIP-1559 transaction build from quote/fee-bound/call and unsigned/signed encoding with typed Encoded/InvalidRequest/UnsupportedNetwork/InvalidSignature outcomes), `decode_transaction_flow`/`DecodeTransactionTask` (strict canonical unsigned/signed decode with signed payload hash or DecodeFailed) and `verify_and_freeze_flow`/`VerifyAndFreezeTask` (strict signed decode, exact profile chain and fixed allowed bridge call check, frozen signed bytes/transaction hash, or named InvalidSignature/DecodeFailed/ProfileMismatch/call refusals) operations with explicit reject cells and empty `open`. The bare `encode_unsigned_transaction`/`encode_signed_transaction`/`decode_transaction`/`signing_digest`/`transaction_hash`/`validate_signed_transaction_for_profile` root exports and `EvmTransaction` public constructors are withdrawn; Host bridge write encodes its plan/signed artifacts only through `EncodeTransactionTask` and tests decode sent bytes through `DecodeTransactionTask`, keeping the two immutable profiles non-interchangeable, EIP-1559 field/signature format and original evm_codec/evm_profile vectors unchanged.
- **Solana AssessFees operation (I26c)**: `uniclaviger-solana-cctp` exposes the closed `assess_fees_flow`/`AssessFeesTask` operation (`AssessFeesInput::{AccountBytes, Rent, Assess}` with `SolanaFeeAccount::{BurnEvent, UsedNonce, RecipientAta, Explicit}` and `AssessFeesOutcome::{AccountBytes, Rent, Costs}`, explicit reject cells and empty `open`) owning the Solana fee/rent account sizes (burn event account 428, destination used-nonce 9, recipient ATA 165, explicit byte count), checked/unknown rent fact conversion and the explicit network-fee/rent/payer-balance check. Known positive values become checked `NativeFee`/`SolanaRentEstimate` facts, zero or invalid quotes remain explicit Unknown UnsupportedFormat and unknown reasons are preserved (never zero-filled), and insufficient chain fee/rent plus missing-account (`account_bytes == 0`) refusals keep their original codes and stages. `plan_burn`/`plan_receive` reuse the operation, Host `solana_rent_fact`/`solana_fee_quote` drive only `AssessFeesTask` for account sizes/rent conversion plus the unchanged RPC reads (no Host `SolanaRentEstimate::new`, hardcoded 428/9/165 or fee/rent judgement), and the old bare `SolanaCctpTask::assess_fees` entry is withdrawn; original fee and simulate-fixtures assertions remain unchanged.
- **Solana burn/receive instruction operations (I26d)**: `uniclaviger-solana-cctp` exposes the closed `plan_burn_flow`/`PlanBurnTask` (`PlanBurnInput`/`PlanBurnOutcome`), `plan_receive_flow`/`PlanReceiveTask` (`PlanReceiveInput`/`PlanReceiveOutcome`), `compile_flow`/`CompileTask` (`CompileInput`/`CompileOutcome`), `assemble_burn_flow`/`AssembleBurnTask` (`AssembleBurnInput`/`AssembleBurnOutcome`) and `assemble_receive_flow`/`AssembleReceiveTask` (`AssembleReceiveInput`/`AssembleReceiveOutcome`) operations with explicit reject cells and empty `open`: burn/receive validation and instruction planning, canonical legacy message compilation (digest/required signers/1,232-byte bound), two-signature burn envelope assembly with owner/event/message-account layout validation and single-signer receive envelope assembly live only there. The old bare `SolanaCctpTask::plan_burn`/`plan_receive`/`compile`/`assemble_frozen_burn_signed_bytes`/`assemble_frozen_signed_bytes` entries are withdrawn, Host burn/receive placeholder/real planning, compilation and assembly drive only the typed operations (no Host duplicate instruction assembly path), and `solana-tx` keeps its KLend-only position allowlist free of bridge CCTP programs; original two-signature placeholder, program rejection, zero-broadcast and full-envelope assertions remain unchanged.
- **Solana event extraction and event-account operations (I26b)**: `uniclaviger-solana-cctp` exposes the closed `extract_sent_flow`/`ExtractSentTask` (`ExtractSentInput::{Account, Transaction}`, `ExtractSentOutcome::{Event, EventAccounts, Rejected}`), `extract_received_flow`/`ExtractReceivedTask`, `check_event_account_flow`/`CheckEventAccountTask` (`CheckEventAccountOutcome::Status(EventAccountStatus)`) and `match_event_template_flow`/`MatchEventTemplateTask` operations with explicit reject cells and empty `open`: source `MessageSent` event-account decoding, fixed TokenMessengerMinterV2 program identity and event account position lookup in an observed transaction (`ObservedSolanaTransaction`/`ObservedSolanaInstruction`), destination `MessageReceived` event-CPI decoding, read-only event-account status/rent-payer presentation and the Solana event-account placeholder template comparison live only there. The old `SolanaCctpTask::extract_message_sent_event`/`extract_message_received_event`/`check_event_account_status` methods and Host `solana_event_message_matches_template`/manual program-position scanning are withdrawn; Host routes event proof/status/fact reads through `ExtractSentTask` and template checks through `MatchEventTemplateTask`, and original event/event_account vectors, wrong-event refusals and zero-effect behavior remain unchanged.
- **Solana ResolveRecipient operation (I26a)**: `uniclaviger-solana-cctp` exposes the closed `resolve_recipient_flow`/`ResolveRecipientTask` operation (`ResolveRecipientInput::{Address, Observed}`, `ResolveRecipientOutcome::{Address, Recipient, Rejected}`, explicit reject cells and empty `open`) owning canonical native-USDC ATA derivation and observed token/mint account existence, owner, mint, frozen-state and derivation checks; missing ATA, wrong owner/mint or non-canonical/frozen accounts refuse without creating or funding any account. `plan_burn`/`plan_receive` reuse the operation, Host `read_solana_recipient`/`resolve_recipient_address`/`source_verified_from_raw` and burn/receive reads call only the operation, and Host `derive_usdc_ata`, `read_mint_account` and manual ATA byte/mint/owner parsing are deleted; original ATA vectors and zero-effect refusals stay unchanged.
- **Shared component contracts**: only task state machines/session/declared input-answer-outcome types are exposed; internal reader/decode/wire/helper modules are private with compile_fail + boundary tests. Entries include each crate's `validate_address_flow`, `bind_flow`, `view_flow`, `unbind_flow`, `resolve_wallet_flow`, `freeze_target_flow`, `seal_report_flow`, `binding_flow`, `query_flow`, `position_confirmation_flow`, `position_execution_flow`, and bridge `list_routes_flow`/`check_protocol_amount_flow`/`quote_transfer_flow`/`prepare_transfer_flow`/`bridge_step_simulation_flow`/`bridge_step_execution_flow`/`bridge_attestation_flow`. The deleted v1 confirmation and execution tasks are not public; only crate-private test-only historical `historical_write_intent_flow`/`historical_write_execution_flow` input machines and `write_task::historical` input rules remain non-executable.
- **Plugin contracts**: `read_account_flow`/`scan_accounts_flow`/`read_batch_flow`/`check_network_flow`/`read_transaction_flow`, `scope_decode_flow` (closed with explicit reject cells), `read_sections_flow` (closed ReadSections machine, see `src/task.rs`), `metrics_read_flow`/`read_obligation_pnl_flow`/`read_vault_pnl_flow`/`read_vault_metrics_flow`/`read_liquidity_pnl_flow`/`read_strategy_metrics_flow` (closed), `compile_position_flow`, `verify_frozen_flow`, `decode_message_flow`, `decode_transaction_flow` (closed with explicit reject cells), `tx_submit_flow`, `read_blockhash_flow`, `quote_fee_flow`, `quote_rent_flow` (closed with explicit reject cells), `read_binding_flow` (closed), `commit_binding_flow` (closed), `create_position_preview_flow` (closed), `load_position_preview_flow` (closed), `claim_position_preview_flow` (closed), `record_position_signature_flow` (closed) and `close_position_preview_flow` (closed), terminal task machines (`address_input_flow`, `confirm_rebind_flow`, `output_projection_flow`, `output_write_flow`, all with explicit reject cells and no open states), the non-executable `historical_write_confirmation_flow` historical input table and private historical answer rule (not a task entry; the deleted v1 TTY confirmation path has no executable source or Host runner branch), and bridge `cctp_quote_flow`/`cctp_message_flow`/`iris_attestation_flow`/`evm_rpc_flow`/`solana_cctp_flow`/`assess_fees_flow`/`resolve_recipient_flow`/`extract_sent_flow`/`extract_received_flow`/`check_event_account_flow`/`match_event_template_flow`/`plan_burn_flow`/`plan_receive_flow`/`compile_flow`/`assemble_burn_flow`/`assemble_receive_flow`; Host exchanges data with public tasks only through injected ports.
- **CLI command recognition**: argv command recognition, bridge-before-position dispatch, root aliases, help/version branches and error ordering are answered only by `uniclaviger_terminal` `parse_root_argv`/`show_help`/`show_version`; Host consumes only the recognized command/parameters and keeps no duplicate bridge/position token tables.
- **Single runtime now, request-id, nonce and handle entry**: the CLI Host exposes `RuntimeNow` (`host/mod.rs`) as its single runtime `now` inlet (`RuntimeNow::system()` production, `HostClock` fake-clock interface unchanged); each logical event samples one timestamp and passes it to all consumers, preserving request time, position `run.now`, bridge step re-fetch, original monotonic/backwards checks, TTL 299999/300000 boundaries, and request-id format/time point. `RuntimeNow` is also the single CLI Host request-id constructor: invocation `req-{millis}`, deterministic bridge source `req-bridge-{tag}-{hash24}`, and bridge signer/owner/event ids `bridge-{digest16}-{step}[-0|-event]` keep their original formats and generation points; callers no longer concatenate request ids and the bridge free helper is removed. The same runtime entry owns the single process-local preview sequence and frozen preview-nonce formats: bridge preview nonce `{millis}-{seq:x}-{pid:x}` and position confirmation nonce fixed-width 32-hex; the old bridge `preview_nonce` free helper and position `ProductionNonce` counter are removed, bridge write requests the runtime nonce at the original simulation point, and production positions use `RuntimeNow` as the `PositionNonceSource` port. The CLI Host runtime (`bridge_read.rs` `read_evm_transaction_nonce`) owns the single pending EVM nonce request through the Host retry table; each simulation round configures that read unchanged into exactly one checked transaction through the evm `EncodeTransactionTask`, and no caller or plugin recomputes or formats the nonce. The same CLI Host runtime owns the deterministic bridge resource identifiers (transfer id `bridge-<40 hex>`, approve transfer id `approve-<40 hex>`, simulated burn message id and placeholder event-account address) with unchanged seed fields, byte derivation and generation points; old bridge free id constructors are removed and callers consume runtime-issued values. Position execution issues explicit same-bytes resend sequence numbers only through the Host runtime `PositionDelivery` table helper (`has_resend_budget`/`take_resend_sequence`, counter increment once), preserving the bounded status/resend behavior. The Signer Host samples one process-local monotonic `Instant` elapsed millisecond value through `RuntimeNow` (`server.rs`) per timer or readiness event; `engine.rs` keeps injected `now_ms` parameters and only compares monotonic elapsed deadlines, never mixing or subtracting the CLI wall-clock time base, carries the Host-minted request id unchanged to responses and audit without constructing ids, and constructs no transaction nonce. Event-account handles are issued only by the Signer Host runtime helper `RuntimeHandles::allocate_event_account_handle` (`host_internal.rs`) through the closed `GenerateHandleTask` after key generation with the original parse/collision rejection and key-drop-on-failure order; restart forgets old handles and allocations remain in-memory only. No CLI wall-clock value is subtracted from or mixed with Signer elapsed time, and no scheduling or concurrency strategy was added.
- **v2 position model and errors**: `uniclaviger-data::position` defines frozen `PositionRequest`/`PositionAction`/`PositionSnapshot`/`PositionPlan`/`SimulationReceipt`/`PositionReport`/`PositionError`; `PositionTask` is the sole official decision gate, and the old bare plan entry rejects restricted inputs. Confirmation digest domain is `kamino-write-confirmation/v2` (SHA-256 canonical payload), TTL fixed at 300,000 ms, `now >= expiresAt` expires, and clock regression is rejected; previews live at `position-previews/v2/<digest>.json`, with cross-process lock + CAS one-time claim.
- **Bridge data/component/authority contracts**: `uniclaviger-data::bridge` holds frozen route facts (source/destination chain pairs; the approved four-route direction policy lives only in bridge-transfer `ListRoutes`), amounts/fees, burn message/Iris attestation, simulation receipts, durable `BridgeTransferRecord` (`bridge-transfer/v1`), immutable `BridgePreviewRecord` (`bridge-preview/v1`) with record `current_preview_digest` pointer/history, `FrozenSignedBytes`, errors/unknowns, and `BridgeReport` (`bridge-output/v1`). Confirmation digest domain is `uniclaviger-bridge-confirmation/v1`; preview execution-authority TTL 300,000 ms; namespaces `bridge-transfers/v1` and `bridge-previews/v1`. `HostExclusiveBridgeRecordWrite` belongs uniquely to `BridgeRecordTask`; `HostExclusiveBridgePreviewWrite` belongs uniquely to `BridgePreviewTask`; bridge signer/event-account tasks reuse `SignExactDigest` and `BridgeSubmitTask` reuses `ExternalTransactionBroadcast`; route permission/refusal belongs only to `ListRoutesTask`, explicit amount/fee-bound terms belong to `CheckProtocolAmountTask`, Standard/Fast mode, standard fee, Fast capacity, quote bounds/max-debit/minimum-received/fee-limit and unknown-cost policy belong only to `QuoteTransferTask`, prepare recipient/quote/allowance preconditions and known gaps belong only to `PrepareTransferTask`, EVM chain-id verification, pending-nonce read, EIP-1559 fee-quote/headroom and gas estimate belong only to `VerifyNetworkTask`/`ReadNonceTask`/`ReadFeeQuoteTask`/`EstimateGasTask`, allowance observation and approve decision belong only to `ReadAllowanceTask`/`DecideApprovalTask`, and cctp carries protocol constants, protocol fee terms and mode reporting without a route table, quote policy or amount/bound policy; data quote/record/preview construction no longer derives or validates those bounds.
- **Host endpoint policy (read-only RPC/Portfolio/Metrics and position RPC)**: the Host runtime (`host/endpoint.rs`) owns built-in endpoint defaults and flag > env > built-in candidate order; the shared Host HTTP adapter (`host/http.rs`) owns URL format validation, wrong-network rejection and pre-I/O guards. Portfolio and Metrics plugins receive only one already-validated base URL and transport with no plugin default, blank fallback or format revalidation; Host-rejected, offline and non-mainnet paths use a zero-I/O rejecting transport (invalid non-blank candidates never fall back). Query/position read retry/backoff stays same-endpoint; blank candidates are skipped; non-mainnet command scopes reject with zero external requests.
- **Host retry decisions**: the Host owns the retry-versus-stop decision table for ReadAccount/ScanAccounts/ReadBatch/CheckNetwork/position reads (`host/rpc.rs`), profile-bound bridge EVM reads (`host/bridge.rs` `retry_evm_outcome`) and bridge Solana RPC reads (`host/bridge.rs` `retry_solana_outcome`); plugins return typed result classes only and expose no control `retryable` decision. EVM reads keep bounded same-endpoint attempts/backoff, 429/timeout retry and wrong-chain/HTTP/JSON-RPC/malformed stop branches, and possible-submit paths are never retried; the EVM plugin's `evm_rpc_flow` and its closed VerifyNetwork/ReadNonce/ReadFeeQuote/EstimateGas/ReadAllowance/DecideApproval flows close `open` with explicit reject cells preserving `None` for illegal events. Solana read retries keep bounded same-endpoint attempts/backoff, transient rate-limit/server/timeout/connection retry and unsupported-network/refusal/JSON-RPC/malformed/failed stop branches; the account-read branch gains no retry, and simulation/send/status paths are never wrapped; the tx-submit plugin returns typed result classes only with no internal retry, and its `tx_submit_flow` closes `open` with explicit reject cells preserving `None` for illegal events.
- **Bridge endpoint and output contracts**: network-specific `--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`, `--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`, `--iris-url`/`UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`; first non-blank invalid rejects with exit 2 without fallback; no config-file endpoint keys, no `--rpc-url`/Solana fallback. Terminal grammar is the single candidate-selection owner and CLI URL-format gate; Host runtime assembles/binds the selected EVM endpoints through the EVM adapter (which only validates the received endpoint and immutable profile) and hands the Iris endpoint to the CCTP Iris adapter (the single Iris endpoint-format validator, which also owns Iris GET headers, HTTP/HTML/shape/transport classification and bounded bridge diagnostics; Host never re-selects, falls back or rewrites those classifications), chain-id verification stays unique in the EVM task, and the bridge Solana mainnet candidate is resolved once in Host runtime endpoint assembly. `bridge-output/v1` is independent from `tx-output/v2` (old position output/commands unchanged); exit 0 valid query/partial or successful simulation/confirmed step, exit 1 business failure or submit unknown, exit 2 syntax stderr-only.
- **States and exit**: `tx-output/v2` `status` values are `simulated`, `confirmed`, `refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, `unknown`; `simulated`/`confirmed` exit 0, other business states exit 1, errors other than syntax/help write only stderr, syntax errors exit 2. Only `confirmed`/`finalized` with `err=null` may be booked; `processed` does not count as filled; unknown after send always retains the local signature and first queries `getSignatureStatuses`, never re-signs. `bridge-output/v1` separates `stepResult` from `transferStatus`, uses three-way `submitted` (`false`/`true`/`unknown`), exact decimal amount strings, nullable fields with `missingReasons`, and unknown facts with reasons.
- **Signing and key boundary**: `uniclaviger` CLI does not link OpenSSL, does not read keys/passphrases, does not touch the OS keychain, and connects only to the Unix sign socket (`GetIdentity`/`SignMessage` v1/v2); `uniclaviger-signer` owns encrypted PKCS#8 keys in separate `solana_ed25519` (Ed25519) and `evm_ecdsa` (secp256k1) slots with independent unlock state/idle timeout/cooldown/audit/capabilities, key-file permission checks (`0600`/parent `0700`/owner/non-symlink), `mlock`/zeroize, sign/control socket separation, peer UID, legacy single-key = one Solana slot, and fail-closed `hardware` provider. Solana CCTP burn uses a persistent-keyless one-time in-memory Ed25519 event-account capability bound to transfer id/burn step/Solana chain/public key/handle/300,000 ms expiry, wiped/retired after use; it is not a slot and cannot sign arbitrary digests/EVM/other transfers, and its secret never enters Host/store/preview/audit. P0 does not reclaim event rent (display/manual guidance only).

## CLI operations and current limits

- Read-only/binding: `bind`, `view`/`show`, `unbind`/`clear`, `query`/`positions`, optionally with `--json`, `--network <mainnet-beta|devnet|testnet>`, `--config <id>`, `--rpc-url`, `--portfolio-url`, `--metrics-url`; only real `mainnet-beta` is supported, and `devnet`/`testnet` are rejected with `UnsupportedNetwork` before any HTTP/RPC. Endpoint precedence CLI flag > environment variable > built-in default (`https://api.mainnet-beta.solana.com`/`https://api.kamino.finance`). Old behavior is unchanged.
- Four v2 manual position-management commands (only `mainnet-beta`): `deposit-collateral --liquidity-base-units N`, `withdraw-collateral (--collateral-base-units N | --all)`, `repay --liquidity-base-units N`, `borrow --liquidity-base-units N`; shared `--market`/`--reserve`/`--obligation`/`--wallet`/`--json`/`--config`/`--rpc-url`/`--signer-socket` (execute-only)/`--simulate-only`/`--execute --confirm-digest <64 hex>`. Amounts must be canonical ASCII decimal `1..=18446744073709551614`; `repay --all` is invalid; `deposit` may atomically create a Vanilla obligation when no position exists and `--obligation` is omitted (other operations never auto-create).
- Bridge commands: `routes`, `quote`, `prepare`, `approve`, `burn`, `status`, `resume`, `reattest`, `receive`; chains `ethereum-mainnet`/`arbitrum-one`/`solana-mainnet-beta` and only the four bidirectional native-USDC routes; canonical USDC amount `0 < amount <= 10000000` (≤6 decimals), fee bound `< amount`, Standard default / explicit Fast. Write commands (`approve`, `burn`, `receive`) default to simulate-only, require `--execute --confirm-digest <64 hex>` with 300,000 ms execution-authority TTL, immutable preview under `bridge-previews/v1`, durable record current pointer under `bridge-transfers/v1` with record-revision CAS, at most one claim/signature per preview under concurrency, zero broadcast on local verify failure. `approve` is EVM-source only, exact needed amount to reviewed CCTP spender, skipped when sufficient, never unlimited, no auto-revoke. Solana recipient ATA must already exist (no auto-create). Status/resume/reattest require no signer/session/preview, never redo approve/burn, never trigger a new burn; multiple candidates require explicit `--message-id`; unknown outcomes retain facts and never auto re-burn/re-sign; third-party completion never resends; consumed without destination credit is pending verification; bounded Iris waiting does not affect existing burn eligibility.
- **Default simulation (position)**: no mode flag is fully equivalent to `--simulate-only`: read a single RPC, build plan, estimate fee/rent, exactly one `simulateTransaction`, output `status=simulated`, `submitted=false`, `signature=null`; never prompt TTY, never read/open signer socket (even if set), never call `sendTransaction`/`getSignatureStatuses`, never write preview.
- **Unique send syntax**: original parameters plus `--execute --confirm-digest <64 hex>`; single flag, mixing, `--yes`, TTY/stdin/environment authorization, old v1 digest, or duplicate options are all rejected at parse time (exit 2). Official execute on the non-Scope legacy path is authorized by the version-reviewed `RealTaskRunner::production_d1_b` (D1 B); unauthorized assembly returns `ExecutionDisabled` on complete execute (exit 1, zero signer/send). Execution flow `LoadOriginal → ValidateOriginal → Replan → Resimulate → ReadyToSign → IdentityVerified → Claim → single SignMessage → local verification/freeze → sendTransaction (sent once, up to two same-bytes resends) → getSignatureStatuses`; network fee cap 5,000 lamports, rent cap 10,000,000 lamports; single v0 ≤ 1,232 bytes.
- **D1–D4 boundaries**: D1 B allows explicit real mainnet sending but **default and `--simulate-only` only simulate**; D2 A removes legacy TTY/single `--confirm-digest`; D3 A allows `borrow` to borrow a new reserve for the first time on an existing collateralized obligation (must not auto-create an obligation); D4 A `repay` is fixed-amount, `--liquidity-base-units` is the maximum debit cap, no `--all`. Bridge approval only targets the reviewed CCTP spender for the exact needed native-USDC amount; no infinite allowance/auto-revoke.
- **Scope simulation-only limit and single verified-market execution allowlist**: outside the one reviewed existing-position market/reserve allowlist (Btu8835 market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`, USDC reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, TWAP-disabled single-segment spot index 13, Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH`, no Pyth/Switchboard/Farm), whenever any deposit/borrow/non-target reserve/new target depends on Scope, that round's usage ceiling is `SimulationOnly`. Default and `--simulate-only` success returns `status=simulated`, `submitted=false`, `signature/confirmationDigest/expiresAt/nextAction=null`, `warnings=["SimulationOnly"]`, **writes no preview**, does not open signer, does not send, does not query status; even with an old valid non-Scope confirmation, `--execute` re-planning a non-allowlisted Scope plan (including only a non-target reserve depending on Scope) must refuse before signing with `ExecutionDisabled` (exit 1) and zero effect. The allowlist is private write-transaction `AssessPlan` policy keyed by exact market/reserve/feed binding and same-batch on-chain traits supplied as KLend evidence/config facts; matched existing-position plans (including stale-only obligation/reserve refresh without Farm sync) may produce a normal executable digest/expiresAt/preview and still use all digest/TTL/replan/re-simulate/signer/preview/limit/risk/liquidity gates; other markets with the same shape, new targets and all other stale/Farm paths stay fail-closed. Only single-segment spot/TWAP `OraclePrices` verified by this repository's evidence are supported (owner `HFn8Gn…9MF2fWJ`, 28,712 bytes, discriminator `598076dd0648b492`); a reserve with `max_twap_divergence_bps == 0` uses the KLend token-info TWAP-disabled form and still requires/validates its single-segment spot chain and spot freshness/heuristic/usage checks; multi-segment/Switchboard/mixed rejected; prices only from the Clock in the same final batch B, never local time or old prices.
- **Stale/Farm simulation-only extension (R17–R19, T40–T48)**: only for existing positions, existing single-segment Scope reserves, and the four operations with an existing valid delegated collateral Farm UserState, `SimulationOnly` throughout, except the single verified market/reserve allowlist stale-only refresh without Farm configuration/state (normal executable gates apply). Stale admission is explicit: stale=1 on obligation and target/non-target **single-segment Scope** reserves may be refreshed individually in the same transaction with explicit current-round B new prices (no same-slot no-price rollback, no old-price flag fill), non-Scope stale/Pyth stale not admitted; V2 auto-syncs target and non-target existing delegated collateral Farms, `repay`/`borrow` target debt farm must be empty (once configured rejected with `UnsupportedConfiguration`); **first version does no Init** (UserState must exist and be delegated), **standalone Farm operations unsupported** (no stake/unstake/claim/reward command), no new V1 Farm refresh or splitting. Receipts verify FarmState/UserState/stake diff and all T24 existing receipts in the same simulation post readback; mismatch between B and post diff is rejected.
- **T39 correction**: real SPL Mint base layout is 82 bytes (mint identity comes from the account address, not from bytes[0..32]); `validate_mint_account` and fixtures were updated to the real layout, and T29 real mint bytes positive/negative cases cover it.
- **T48 mainnet unsigned simulation test (unsigned only, simulation only)**: original wallet/market/obligation/USDC target `withdraw-collateral --collateral-base-units 1000` and separate `deposit-collateral --liquidity-base-units 100` succeeded (`status=simulated`, exit 0, `submitted=false`, signature/digest/expiresAt/nextAction all null, warnings include `SimulationOnly`, zero signer/send/status, no preview, exactly one simulate; Farm actually passed). The other original cases all exited 1 with complete reports and zero simulate/sign/send/preview: `deposit 1000` → `InsufficientAmount`, `repay 1000` → `NoDebt`, `borrow 1000` → `NetValueRemainingTooSmall`. **Real signing/sending/on-chain inclusion unproven**; D1 B real sending capability is retained in the production constructor but listed as unverified. The old T28 recordings are old-engine fail-closed refusals, not success evidence.
- **Bridge excluded/P1 limits**: no USDC.e/wrapped/other assets, same-chain or EVM-to-EVM, other bridges, swap/split/batch, arbitrary messages/hooks/contract calls, custody, sponsorship/destination gas payment, background auto-signing, arrival/refund guarantee, automatic ATA creation, automatic rent reclaim, automatic allowance revocation/cleanup, history UI, or timed notifications. P0 shows residual allowance/event-account rent with manual guidance only.

## Signing boundary (summary)

- CLI Host (`uniclaviger`): does not read keys/passphrases, does not depend on OpenSSL, does not connect to the control socket; execute mode connects only to the sign socket for `GetIdentity`/`SignMessage` (v1) or versioned v2 per-slot requests/event-account capability. `--signer-socket` takes precedence over `UNICLAVIGER_SIGNER_SOCKET` and is resolved only in execute mode; path must be absolute, ≤107 bytes, no whitespace/NUL. Bridge simulation/read-only commands never resolve/open the signer socket.
- Signer Host (`uniclaviger-signer`): `serve --socket --control-socket --key --public-key [--evm-key --evm-public-key --evm-address] [--idle-timeout]` starts all configured slots `Locked`; `unlock` reads the passphrase only from `/dev/tty` (echo disabled) or an inherited fd, sends one over the control socket, and immediately zeroizes; `lock`/`status` query control; `--slot solana_ed25519|evm_ecdsa` selects v2 slot-tagged unlock/lock/status (omitted keeps legacy Solana-only behavior; missing slot never guessed). Key files for both slots must be regular non-symlink files, correct owner, 0600, parent 0700, absolute, distinct; use OpenSSL EVP encrypted PKCS#8 (Ed25519 or secp256k1) and reject plaintext/wrong types/identity mismatch. Public key mismatch rejects caching. Each slot has separate idle timeout default 300s, explicit lock/idle/SIGTERM/SIGINT/key-file inode/mtime/size change locking, failed-unlock cooldown (default 5 attempts/30s), and audit. Socket directory 0700/socket 0600/accept checks peer UID; `hardware` provider unimplemented and fail-closed. A one-time in-memory ephemeral Solana event-account capability (not a slot, 300000 ms expiry, wiped/retired) is allocated only through Signer Host `AllocateEventTask` and signs only one frozen burn transaction. Details in `docs/signing/README.md`, `signer-host.md`, `limits.md`, `key-generation.md`.

## Verification and evidence entries

- **Architecture/requirements/tasks/acceptance text (read-only)**: `plans/20261225T1140Z-position-management/` (requirements R1–R19, architecture §1–§15, tasks T01–T48, amendments, acceptance §1–§9). T29–T48 isolated offline verification: `cargo fmt --all -- --check`, `cargo check --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --all-targets`, `cargo test --locked --offline --workspace --doc`. Cross-chain bridge plan: `plans/20261228T1258Z-cross-chain-bridge/` (requirements R1–R20, architecture, tasks F01–F12/I01–I12, amendments) — `plans/` read-only. This project has no GitHub CI (per README).
- **Operational docs**: `docs/README.md` (documentation index); `docs/getting-started.md` (install and first commands); `docs/agent-plugin.md` (plugin/skills installation/validation, twelve skills); `docs/cli.md` (complete CLI syntax, read-only, position-management and bridge commands, confirmation/execution flow, `tx-output/v2`, `bridge-output/v1`, endpoints, Scope limits, smoke); `docs/bridge.md` (bridge routes/commands/endpoints/previews/records/dual-slot signer/excluded/P1/honest limits); `docs/security.md` (`SECURITY.md`, security model and honest limitations including bridge); `docs/architecture.md` (five layers, 24 crates, contracts); `docs/development.md` (checks, validation, docs/KB workflow); `docs/position-scope.md`; `docs/position-stale-farm.md`; `docs/position-output-migration.md`; `docs/signing/` (dual-slot key generation, Signer Host, event-account capability, limits). `README.md` is the concise public landing page; `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, and `CODE_OF_CONDUCT.md` are root project files.
- **Test entries**: `crates/host/cli/tests/` (`position_cli`, `position_modes`, `position_flow`, `position_execute`, `position_replay`, `position_tracking`, `position_endpoint`, `position_scope_cli`, `position_scope_capture`, `position_docs`, `bridge_cli`, `bridge_modes`, `bridge_flow`, `bridge_execute`, `bridge_status`, `bridge_resume`, `bridge_endpoint`, `bridge_fault`, `bridge_docs`, `bridge_compatibility`, `write_acceptance`, `write_wiring`, `write_boundaries`, `signer_boundary_audit`, `mainnet_smoke`, etc.); each plugin's own `tests/` (including `position_farm_capture`, `position_farm`, `bridge` plugin tests, `cctp_quote`, `cctp_message`, `iris_attestation`, `evm_profile`, `evm_endpoint`, `evm_allowance`, `evm_codec`, `evm_receipt`, `solana_cctp_*`, `bridge_machine` etc.); `crates/plugins/terminal/tests/`, `crates/plugins/solana-tx/src/tests.rs`, and each crate's `public_surface`/doctest boundaries.
- **Offline fixture partitions**:
  - Real public read-only capture originals: `fixtures/rpc/position-mainnet/` (T28 history), `fixtures/rpc/position-scope-mainnet/` (T29), `fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json` (T40, SHA-256 `c2f81165…`) and summary; original hashes asserted unchanged by `position_scope_capture`/`position_farm_capture`.
  - Real public read-only capture for Btu8835 TWAP-disabled Scope reserve: `fixtures/rpc/position-btu-mainnet/{withdraw-100.json,accounts.json}` (`synthetic: false`; executable simulate-only receipt with digest/expiresAt/PreviewExpiresIn300Seconds/one preview).
  - Synthetic complete CLI scripts (explicitly `synthetic: true`, never impersonate mainnet capture/success): `fixtures/rpc/position-scope-mainnet/replay/{deposit,withdraw,repay,borrow}.json` (T37); `fixtures/rpc/position-farm-mainnet/replay/{deposit,withdraw,repay,borrow}.json` (T47, final B from T40 raw; synthetic getAccountInfo/blockhash/fee/simulate/post diff).
  - Position/query contracts: `fixtures/positions/contracts/`, `contracts/positions/versions.json` (`portfolio-positions@2026-12-18.1`), `fixtures/transactions/position-output.json`, `position-digest.json`, `contracts/position/tx-output-v2.schema.json`.
  - Solana bridge simulateTransaction replay captures: `fixtures/rpc/solana-bridge-simulate/**` (de-identified real read-only success, top-level JSON-RPC sanitize error, and program error with manifest SHA-256 checks); real Iris HTTP captures `fixtures/iris-http/raw/{cloudflare-403-1010.txt,attestation-ready.json,attestation-pending.json}` plus `fixtures/iris-http/evidence/mainnet-status-ready.json` (read-only status `attestation_ready` for transfer `bridge-1f78…`, canonical attested `messageId=13e52c…`), validated by `scripts/validate_iris_http_fixtures.py`; `bridge_output/v1` optional bounded `diagnostics` (including `iris_http_error`/`iris_non_json_response`/`iris_shape_mismatch`/`iris_transport_error` and `httpStatus`); `mainnet_smoke.rs` includes opt-in read-only Solana bridge burn simulate-only and Iris attestation header smokes. `crates/plugins/cctp` Iris GETs always set `User-Agent: uniclaviger/<version>` and `Accept: application/json`, own Iris base-endpoint validation, classify HTTP/HTML/shape/transport failures and bounded bridge diagnostics without mapping HTTP/Cloudflare to `unsupported_format`, accept real `pending_confirmations` and zero-expiration messages, and bind Solana event-template messages to canonical attested bytes (recording additive `attestedMessageId` last-known fact without mutating immutable record `messageId`). Bridge and position argv option grammars (including shared `--signer-socket` flag extraction, path syntax validation and execute-only flag-over-environment resolution) live only in `uniclaviger_terminal`; the Host runtime only reads the environment candidate and consumes the resolved socket (simulate/read-only ignore env and contact no signer), and the Host `signer_socket.rs` module is deleted.
  - Bridge contracts/vectors: `fixtures/bridge/**` (frozen route/message/Iris/transfer samples marked real/synthetic with hashes; `scripts/validate_bridge_fixtures.py`), `contracts/bridge/bridge-output-v1.schema.json`, `fixtures/transactions/bridge-output.json`; real de-identified read-only Arbitrum approve/burn receipts + Iris pending/ready captures + de-identified `burn_unknown`/`approve_unknown` record fixtures and labelled synthetic reconcile vectors under `fixtures/rpc/evm-bridge-reconcile/` validated by `scripts/validate_evm_reconcile_fixtures.py`; EVM submit-unknown retains the known local tx hash in report/record top-level `burnTx`, and Host status/resume reconcile persisted per-step `burn.tx`/`approve.tx` read-only with idempotent record updates.
- **Mainnet manual smoke (opt-in; not CI; release checklist requires running the read-only bridge simulation smoke once manually and recording observation)**: four tests in `crates/host/cli/tests/mainnet_smoke.rs` are `#[ignore]` and run only with `UNICLAVIGER_RUN_MAINNET_SMOKE=1`; default tests are fully offline, read no real keys, do not touch OS keychain/network. Smoke supports `UNICLAVIGER_SMOKE_OPERATION=deposit|withdraw|repay|borrow`, amounts/`UNICLAVIGER_SMOKE_ALL=1`, the read-only Solana bridge burn simulate-only smoke, and the read-only Iris attestation header smoke; `cargo test` exit 0 itself is not success evidence. Bridge mainnet real signing/sending/on-chain inclusion, actual destination receive/credit, live Fast capacity, real chain fees, live Iris behavior, and public RPC stability are **unproven / post-launch observation** and not release gates.
- **Docs/test consistency**: `position_docs.rs` verifies old docs invariants; `bridge_docs.rs` verifies bridge docs/12 skills/dual-slot/endpoints/`bridge-output/v1`/unverified limits against actual CLI/schema/signer/source; `bridge_compatibility.rs` covers R20 offline old/new compatibility, positive/negative bridge cases, no secrets in output/persist data, CLI signer boundary and EVM endpoint isolation; `boundaries.rs`/`write_boundaries.rs`/`signer_boundary_audit.rs` verify layered dependencies/public surfaces/signing boundary including bridge crates.

## Known limits and documentation sync state

- Docs are synced with `plans/20261225T1140Z-position-management/acceptance.md` §9 T48: `README.md`, `docs/security.md`, `docs/cli.md`, `docs/position-scope.md`, and `docs/position-stale-farm.md` record mainnet **unsigned simulation** success and explicitly state **real signing/sending/on-chain inclusion unproven**; T47 synthetic scripts remain `synthetic: true` and never impersonate mainnet success.
- D1 B real sending belongs to the version-reviewed production constructor for the non-Scope legacy path and the single verified existing-position Scope market/reserve allowlist through the same explicit digest/TTL/replan/re-simulate/signer gates; all other Scope or stale/Farm restricted plans remain `SimulationOnly`, and re-planning a restricted plan with an old valid confirmation returns `ExecutionDisabled` (exit 1) and zero effect. Mainnet real signing/sending/on-chain inclusion for non-Scope D1 B and the verified Scope allowlist is unverified; successful mainnet unsigned simulation is not verified real sending.
- Bridge docs are synced with the actual CLI/schema/exit codes/dual-slot signer/preview immutable + current-pointer semantics. **Bridge mainnet real signing/sending/on-chain inclusion, actual destination receive/credit, live Fast capacity, real chain fees, live Iris behavior, and public RPC stability are unproven/post-launch observations only, never release gates.** No return/refund or arrival guarantee exists; P0 excludes ATA creation, rent reclaim, allowance cleanup/revocation, history UI, and timed notifications.
- Knowledge base tool limit (not a project behavior gap): this repository's `machine!` DSL is not in the scanner's built-in expansion grammar (`machine_tables: 0`); legal state-machine transitions are defined by each crate's `src/task.rs`/`*_task.rs` source and the contract entries above, and branch tables never fabricate transition rows.
- Knowledge base staleness is intentionally reported above: `plugins/solana-cctp` was refreshed through I26d (351 branch rows / 31 test rows); I24a refreshed data/shared (938/100), bridge-transfer (457/19), cctp (370/25), terminal (528/81), evm (601/49) and host (1515/344), and I24b refreshed data/shared (928/100), bridge-transfer (534/21), cctp (308/25), host (1498/344) and terminal (528/81) with re-judged new rows and clean `--diff`; I24c refreshed bridge-transfer (534/21), cctp (308/25) and host (1498/344) with re-judged new rows and clean `--diff`; I24d refreshed bridge-transfer (529/21) and host (1511/344) with re-judged new rows and clean `--diff`; I25a added the evm ReadAllowance/DecideApproval operations, removed the bare allowance classifier/decoder exports and Host re-judgement, and refreshed evm (638/49) and host (1522/344) maps with re-judged new rows and clean `--diff`; I25b added the evm VerifyNetwork/ReadNonce/ReadFeeQuote/EstimateGas operations, removed duplicate fee judgement and hand-guessed defaults, withdrew the old `EvmTask` methods and `from_gas_price`/`EvmFeeBound::from_quote`, and refreshed evm (705/49) and host (1539/344) maps with re-judged new rows and clean `--diff`; I25c added the evm ValidateAsset/ValidateSpender/BuildApproval/BuildBurn/BuildReceive/ValidateCall/DecodeAbiBytes operations, withdrew the bare selector/call-builder/usdc-validator exports and Host `decode_abi_bytes`, and refreshed evm (789/50) and host (1529/344) maps with re-judged new rows and clean `--diff`; I25d added the evm EncodeTransaction/DecodeTransaction/VerifyAndFreeze operations, withdrew the bare transaction codec/validation exports and `EvmTransaction` constructors with Host encode routing only through the typed operations, and refreshed evm (858/50) and host (1530/344) maps with re-judged new rows and clean `--diff`; I25e added the evm ExtractDeposit/ExtractBurn/ExtractReceive/ExtractBurnCandidates/ExtractApproval/ParseReceipt/ReadReceipt operations, withdrew the bare receipt/event exports and `EvmTask::transaction_receipt`, removed Host manual receipt/event/approval log parsing, and refreshed evm (952/50) and host (1522/344) maps with re-judged new rows and clean `--diff`. Root `AGENTS.md`, `docs/knowledge-base-index.md`, `docs/development.md`, `docs/agent-plugin.md`, and the affected crate `AGENTS.md` hand-written content are updated; terminal, host, signer, rpc, evm, cctp, tx-submit, portfolio, metrics, solana-tx, data/shared, positions-query, position-reconcile, task-contract and store tables were refreshed with `branch_map_rust.py` through I06c, I07, I08a, I08b, I08c, I08d, I08e, I09a, I09b, I09c, I09d, I09e, I09f, I10a, I10b, I10c, I10d, I11a, I11b, I11c, I11d, I11e, I11f, I12, I13a, I13b, I13c, I14a, I14b, I14c, I14d, I15a, I15b, I15c, I16a, I16b, I16c, I16d, I16e, I16f, I17a, I17b, I17c, I18a, I18b, I18c, I18d, I18e, I19a, I19b, I20a, I20b, I20c, I20d, I21a, I21b, I22a, I22b, I22c, I22d, I22e, I23a, I23b, I23c, I24a, I24b, I24c, I24d, I25a, I25b, I25c, I25d, I25e and I25f (signer-client 187/24, host 1485/344, host/signer 557/27, openssl-signer 258/27, task-contract 0/27, data/shared 928/100, bridge-transfer 529/21, cctp 308/25, terminal 528/81, evm 966/51), while the other stale generated tables need a separate judged manage-repo-knowledge-base pass; I25f added the evm VerifySignature local signature/signer-role operation, removed Host handwritten secp256k1 verification and routed Host local verification/freeze only through evm operations, and refreshed evm (966/51) and host (1485/344) maps with re-judged new rows and clean `--diff`; I26a added the solana-cctp ResolveRecipient operation, removed Host manual ATA derivation/parsing and duplicate ATA checks, and refreshed solana-cctp (294/29) and host (1477/344) maps with re-judged new rows and clean `--diff`; I26b added the solana-cctp ExtractSent/ExtractReceived/CheckEventAccount/MatchEventTemplate operations with fixed program/event-position ownership, removed Host duplicate template checking and manual instruction scanning, and refreshed solana-cctp (320/31) and host (1470/344) maps with re-judged new rows and clean `--diff`; I26c added the solana-cctp AssessFees operation, removed Host duplicate fee/rent judgement and hardcoded Solana account sizes, withdrew the old bare `SolanaCctpTask::assess_fees` entry, and refreshed solana-cctp (338/31) and host (1474/344) maps with re-judged new rows and clean `--diff`. I26d added the closed solana-cctp PlanBurn/PlanReceive/Compile/AssembleBurn/AssembleReceive operations, withdrew the old bare SolanaCctpTask planning/compile/assembly entries and Host direct instruction assembly, kept the solana-tx allowlist bridge-free, and refreshed solana-cctp (351/31), host (1483/344) and solana-tx (133/37) maps with re-judged new rows and clean `--diff`.

## Maintenance

After updating any unit, run the skill script (uv + tree-sitter) with `--diff` on that unit, re-judge only affected rows, fill them with `--write --prune`, and finally run `--diff` to confirm no missing rows; after changing a diagram, actually render it with `@mermaid-js/mermaid-cli`. Detailed tools and field rules are in `engineering-judgement-toolkit/skills/manage-repo-knowledge-base/`.

<!-- root-index:begin -->
## Crates

| crate | path | language | knowledge base |
| --- | --- | --- | --- |
| `uniclaviger-component-bridge-transfer` | `crates/components/bridge-transfer` | rust | [knowledge base](crates/components/bridge-transfer/AGENTS.md) · [branches](crates/components/bridge-transfer/AGENTS.md#branches) · [tests](crates/components/bridge-transfer/AGENTS.md#tests) |
| `uniclaviger-component-position-reconcile` | `crates/components/position-reconcile` | rust | [knowledge base](crates/components/position-reconcile/AGENTS.md) · [branches](crates/components/position-reconcile/AGENTS.md#branches) · [tests](crates/components/position-reconcile/AGENTS.md#tests) |
| `uniclaviger-component-positions-query` | `crates/components/positions-query` | rust | [knowledge base](crates/components/positions-query/AGENTS.md) · [branches](crates/components/positions-query/AGENTS.md#branches) · [tests](crates/components/positions-query/AGENTS.md#tests) |
| `uniclaviger-component-task-contract` | `crates/components/task-contract` | rust | [knowledge base](crates/components/task-contract/AGENTS.md) · [branches](crates/components/task-contract/AGENTS.md#branches) · [tests](crates/components/task-contract/AGENTS.md#tests) |
| `uniclaviger-component-wallet-binding` | `crates/components/wallet-binding` | rust | [knowledge base](crates/components/wallet-binding/AGENTS.md) · [branches](crates/components/wallet-binding/AGENTS.md#branches) · [tests](crates/components/wallet-binding/AGENTS.md#tests) |
| `uniclaviger-component-write-transaction` | `crates/components/write-transaction` | rust | [knowledge base](crates/components/write-transaction/AGENTS.md) · [branches](crates/components/write-transaction/AGENTS.md#branches) · [tests](crates/components/write-transaction/AGENTS.md#tests) |
| `uniclaviger-data` | `crates/data/shared` | rust | [knowledge base](crates/data/shared/AGENTS.md) · [branches](crates/data/shared/AGENTS.md#branches) · [tests](crates/data/shared/AGENTS.md#tests) |
| `uniclaviger-host` | `crates/host/cli` | rust | [knowledge base](crates/host/cli/AGENTS.md) · [branches](crates/host/cli/AGENTS.md#branches) · [tests](crates/host/cli/AGENTS.md#tests) |
| `uniclaviger-host-signer` | `crates/host/signer` | rust | [knowledge base](crates/host/signer/AGENTS.md) · [branches](crates/host/signer/AGENTS.md#branches) · [tests](crates/host/signer/AGENTS.md#tests) |
| `uniclaviger-kernel` | `crates/kernel/form` | rust | [knowledge base](crates/kernel/form/AGENTS.md) · [branches](crates/kernel/form/AGENTS.md#branches) · [tests](crates/kernel/form/AGENTS.md#tests) |
| `uniclaviger-cctp` | `crates/plugins/cctp` | rust | [knowledge base](crates/plugins/cctp/AGENTS.md) · [branches](crates/plugins/cctp/AGENTS.md#branches) · [tests](crates/plugins/cctp/AGENTS.md#tests) |
| `uniclaviger-evm` | `crates/plugins/evm` | rust | [knowledge base](crates/plugins/evm/AGENTS.md) · [branches](crates/plugins/evm/AGENTS.md#branches) · [tests](crates/plugins/evm/AGENTS.md#tests) |
| `uniclaviger-klend` | `crates/plugins/klend` | rust | [knowledge base](crates/plugins/klend/AGENTS.md) · [branches](crates/plugins/klend/AGENTS.md#branches) · [tests](crates/plugins/klend/AGENTS.md#tests) |
| `uniclaviger-metrics` | `crates/plugins/metrics` | rust | [knowledge base](crates/plugins/metrics/AGENTS.md) · [branches](crates/plugins/metrics/AGENTS.md#branches) · [tests](crates/plugins/metrics/AGENTS.md#tests) |
| `uniclaviger-openssl-signer` | `crates/plugins/openssl-signer` | rust | [knowledge base](crates/plugins/openssl-signer/AGENTS.md) · [branches](crates/plugins/openssl-signer/AGENTS.md#branches) · [tests](crates/plugins/openssl-signer/AGENTS.md#tests) |
| `uniclaviger-portfolio` | `crates/plugins/portfolio` | rust | [knowledge base](crates/plugins/portfolio/AGENTS.md) · [branches](crates/plugins/portfolio/AGENTS.md#branches) · [tests](crates/plugins/portfolio/AGENTS.md#tests) |
| `uniclaviger-rpc` | `crates/plugins/rpc` | rust | [knowledge base](crates/plugins/rpc/AGENTS.md) · [branches](crates/plugins/rpc/AGENTS.md#branches) · [tests](crates/plugins/rpc/AGENTS.md#tests) |
| `uniclaviger-scope` | `crates/plugins/scope` | rust | [knowledge base](crates/plugins/scope/AGENTS.md) · [branches](crates/plugins/scope/AGENTS.md#branches) · [tests](crates/plugins/scope/AGENTS.md#tests) |
| `uniclaviger-signer-client` | `crates/plugins/signer-client` | rust | [knowledge base](crates/plugins/signer-client/AGENTS.md) · [branches](crates/plugins/signer-client/AGENTS.md#branches) · [tests](crates/plugins/signer-client/AGENTS.md#tests) |
| `uniclaviger-solana-cctp` | `crates/plugins/solana-cctp` | rust | [knowledge base](crates/plugins/solana-cctp/AGENTS.md) · [branches](crates/plugins/solana-cctp/AGENTS.md#branches) · [tests](crates/plugins/solana-cctp/AGENTS.md#tests) |
| `uniclaviger-solana-tx` | `crates/plugins/solana-tx` | rust | [knowledge base](crates/plugins/solana-tx/AGENTS.md) · [branches](crates/plugins/solana-tx/AGENTS.md#branches) · [tests](crates/plugins/solana-tx/AGENTS.md#tests) |
| `uniclaviger-store` | `crates/plugins/store` | rust | [knowledge base](crates/plugins/store/AGENTS.md) · [branches](crates/plugins/store/AGENTS.md#branches) · [tests](crates/plugins/store/AGENTS.md#tests) |
| `uniclaviger-terminal` | `crates/plugins/terminal` | rust | [knowledge base](crates/plugins/terminal/AGENTS.md) · [branches](crates/plugins/terminal/AGENTS.md#branches) · [tests](crates/plugins/terminal/AGENTS.md#tests) |
| `uniclaviger-tx-submit` | `crates/plugins/tx-submit` | rust | [knowledge base](crates/plugins/tx-submit/AGENTS.md) · [branches](crates/plugins/tx-submit/AGENTS.md#branches) · [tests](crates/plugins/tx-submit/AGENTS.md#tests) |

## File tree

```text
.
├── .agents/
│   └── plugins/
│       └── marketplace.json
├── .claude-plugin/
│   ├── marketplace.json
│   └── plugin.json
├── .codebuddy-plugin/
│   ├── marketplace.json
│   └── plugin.json
├── .github/
│   ├── ISSUE_TEMPLATE/
│   │   ├── bug_report.yml
│   │   ├── config.yml
│   │   └── feature_request.yml
│   └── pull_request_template.md
├── .muse-plugin/
│   └── plugin.json
├── contracts/
│   ├── bridge/
│   │   └── bridge-output-v1.schema.json
│   ├── position/
│   │   └── tx-output-v2.schema.json
│   └── positions/
│       ├── field-catalog.json
│       ├── mint-decimals.json
│       ├── source-map.json
│       ├── value-semantics.json
│       └── versions.json
├── crates/
│   ├── components/
│   │   ├── bridge-transfer/
│   │   │   ├── src/
│   │   │   │   ├── digest.rs
│   │   │   │   ├── lib.rs
│   │   │   │   ├── policy.rs
│   │   │   │   ├── status.rs
│   │   │   │   └── task.rs
│   │   │   ├── tests/
│   │   │   │   └── bridge_machine.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   ├── position-reconcile/
│   │   │   ├── src/
│   │   │   │   ├── reconcile/
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   ├── requirements.rs
│   │   │   │   │   ├── session.rs
│   │   │   │   │   └── tests.rs
│   │   │   │   └── lib.rs
│   │   │   ├── tests/
│   │   │   │   ├── support/
│   │   │   │   │   └── mod.rs
│   │   │   │   ├── public_surface.rs
│   │   │   │   └── reconcile_flow.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   ├── positions-query/
│   │   │   ├── src/
│   │   │   │   ├── query/
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   ├── seal.rs
│   │   │   │   │   └── session.rs
│   │   │   │   ├── tests/
│   │   │   │   │   ├── support/
│   │   │   │   │   │   └── mod.rs
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   └── query.rs
│   │   │   │   ├── lib.rs
│   │   │   │   ├── query_task.rs
│   │   │   │   └── results.rs
│   │   │   ├── tests/
│   │   │   │   ├── public_surface.rs
│   │   │   │   └── query_task.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   ├── task-contract/
│   │   │   ├── src/
│   │   │   │   ├── contracts.rs
│   │   │   │   └── lib.rs
│   │   │   ├── tests/
│   │   │   │   ├── bridge_contracts.rs
│   │   │   │   ├── contracts.rs
│   │   │   │   ├── position_contracts.rs
│   │   │   │   └── public_surface.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   ├── wallet-binding/
│   │   │   ├── src/
│   │   │   │   ├── tests/
│   │   │   │   │   ├── binding_flow.rs
│   │   │   │   │   └── mod.rs
│   │   │   │   ├── address.rs
│   │   │   │   ├── binding.rs
│   │   │   │   ├── binding_task.rs
│   │   │   │   ├── lib.rs
│   │   │   │   └── results.rs
│   │   │   ├── tests/
│   │   │   │   ├── binding_flow.rs
│   │   │   │   ├── binding_task.rs
│   │   │   │   └── public_surface.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   └── write-transaction/
│   │       ├── src/
│   │       │   ├── digest.rs
│   │       │   ├── execute.rs
│   │       │   ├── intent.rs
│   │       │   ├── lib.rs
│   │       │   ├── position_digest.rs
│   │       │   ├── position_execution.rs
│   │       │   ├── position_policy.rs
│   │       │   ├── position_task.rs
│   │       │   ├── tests.rs
│   │       │   └── write_task.rs
│   │       ├── tests/
│   │       │   ├── position_machine.rs
│   │       │   └── public_surface.rs
│   │       ├── AGENTS.md
│   │       └── Cargo.toml
│   ├── data/
│   │   └── shared/
│   │       ├── src/
│   │       │   ├── bridge.rs
│   │       │   ├── contracts.rs
│   │       │   ├── lib.rs
│   │       │   ├── oracle.rs
│   │       │   ├── position.rs
│   │       │   ├── positions.rs
│   │       │   ├── shapes.rs
│   │       │   ├── signer.rs
│   │       │   └── write.rs
│   │       ├── tests/
│   │       │   ├── bridge_data.rs
│   │       │   ├── data.rs
│   │       │   ├── oracle_data.rs
│   │       │   ├── position_data.rs
│   │       │   ├── signer_protocol_data.rs
│   │       │   └── write_data.rs
│   │       ├── AGENTS.md
│   │       └── Cargo.toml
│   ├── host/
│   │   ├── cli/
│   │   │   ├── src/
│   │   │   │   ├── host/
│   │   │   │   │   ├── tasks/
│   │   │   │   │   │   ├── authorization.rs
│   │   │   │   │   │   └── execution.rs
│   │   │   │   │   ├── bridge.rs
│   │   │   │   │   ├── bridge_read.rs
│   │   │   │   │   ├── bridge_write.rs
│   │   │   │   │   ├── endpoint.rs
│   │   │   │   │   ├── http.rs
│   │   │   │   │   ├── lifecycle.rs
│   │   │   │   │   ├── machine.rs
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   ├── position.rs
│   │   │   │   │   ├── position_io.rs
│   │   │   │   │   ├── rpc.rs
│   │   │   │   │   ├── tasks.rs
│   │   │   │   │   └── tests.rs
│   │   │   │   ├── bridge_cli.rs
│   │   │   │   ├── lib.rs
│   │   │   │   ├── main.rs
│   │   │   │   └── position_cli.rs
│   │   │   ├── tests/
│   │   │   │   ├── bridge_support/
│   │   │   │   │   ├── clock.rs
│   │   │   │   │   ├── iris.rs
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   ├── rpc.rs
│   │   │   │   │   ├── signer.rs
│   │   │   │   │   ├── store.rs
│   │   │   │   │   └── wire.rs
│   │   │   │   ├── position_cases/
│   │   │   │   │   ├── borrow.rs
│   │   │   │   │   ├── deposit.rs
│   │   │   │   │   ├── mainnet.rs
│   │   │   │   │   ├── repay.rs
│   │   │   │   │   ├── scope.rs
│   │   │   │   │   └── withdraw.rs
│   │   │   │   ├── position_support/
│   │   │   │   │   ├── clock.rs
│   │   │   │   │   ├── mod.rs
│   │   │   │   │   ├── rpc.rs
│   │   │   │   │   ├── signer.rs
│   │   │   │   │   ├── store.rs
│   │   │   │   │   └── wire.rs
│   │   │   │   ├── support/
│   │   │   │   │   └── mod.rs
│   │   │   │   ├── acceptance.rs
│   │   │   │   ├── boundaries.rs
│   │   │   │   ├── bridge_cli.rs
│   │   │   │   ├── bridge_compatibility.rs
│   │   │   │   ├── bridge_docs.rs
│   │   │   │   ├── bridge_endpoint.rs
│   │   │   │   ├── bridge_execute.rs
│   │   │   │   ├── bridge_fault.rs
│   │   │   │   ├── bridge_flow.rs
│   │   │   │   ├── bridge_iris_capture.rs
│   │   │   │   ├── bridge_modes.rs
│   │   │   │   ├── bridge_reconcile.rs
│   │   │   │   ├── bridge_resume.rs
│   │   │   │   ├── bridge_signer_socket.rs
│   │   │   │   ├── bridge_simulate_fixtures.rs
│   │   │   │   ├── bridge_status.rs
│   │   │   │   ├── bridge_submit_diagnostics.rs
│   │   │   │   ├── contract_suite.rs
│   │   │   │   ├── legacy_write_lock.rs
│   │   │   │   ├── mainnet_smoke.rs
│   │   │   │   ├── position_cli.rs
│   │   │   │   ├── position_docs.rs
│   │   │   │   ├── position_endpoint.rs
│   │   │   │   ├── position_execute.rs
│   │   │   │   ├── position_farm_capture.rs
│   │   │   │   ├── position_flow.rs
│   │   │   │   ├── position_harness.rs
│   │   │   │   ├── position_modes.rs
│   │   │   │   ├── position_replay.rs
│   │   │   │   ├── position_scope_capture.rs
│   │   │   │   ├── position_scope_cli.rs
│   │   │   │   ├── position_scope_wiring.rs
│   │   │   │   ├── position_tracking.rs
│   │   │   │   ├── public_surface.rs
│   │   │   │   ├── signer_boundary_audit.rs
│   │   │   │   ├── wiring.rs
│   │   │   │   ├── write_acceptance.rs
│   │   │   │   ├── write_boundaries.rs
│   │   │   │   └── write_wiring.rs
│   │   │   ├── AGENTS.md
│   │   │   └── Cargo.toml
│   │   └── signer/
│   │       ├── src/
│   │       │   ├── engine.rs
│   │       │   ├── host_internal.rs
│   │       │   ├── lib.rs
│   │       │   ├── main.rs
│   │       │   └── server.rs
│   │       ├── tests/
│   │       │   ├── support/
│   │       │   │   └── mod.rs
│   │       │   ├── e2e.rs
│   │       │   ├── engine.rs
│   │       │   ├── event_account.rs
│   │       │   └── keychain_unlock.rs
│   │       ├── AGENTS.md
│   │       └── Cargo.toml
│   ├── kernel/
│   │   └── form/
│   │       ├── src/
│   │       │   └── lib.rs
│   │       ├── tests/
│   │       │   └── form.rs
│   │       ├── AGENTS.md
│   │       └── Cargo.toml
│   └── plugins/
│       ├── cctp/
│       │   ├── src/
│       │   │   ├── constants.rs
│       │   │   ├── iris.rs
│       │   │   ├── lib.rs
│       │   │   ├── message.rs
│       │   │   ├── quote.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── cctp_message.rs
│       │   │   ├── cctp_quote.rs
│       │   │   ├── iris_attestation.rs
│       │   │   ├── iris_http_transport.rs
│       │   │   └── public_surface.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── evm/
│       │   ├── src/
│       │   │   ├── allowance.rs
│       │   │   ├── calldata.rs
│       │   │   ├── encode.rs
│       │   │   ├── endpoint.rs
│       │   │   ├── event.rs
│       │   │   ├── lib.rs
│       │   │   ├── nonce_gas.rs
│       │   │   ├── profile.rs
│       │   │   ├── receipt.rs
│       │   │   ├── task.rs
│       │   │   └── usdc.rs
│       │   ├── tests/
│       │   │   ├── evm_allowance.rs
│       │   │   ├── evm_codec.rs
│       │   │   ├── evm_endpoint.rs
│       │   │   ├── evm_profile.rs
│       │   │   ├── evm_receipt.rs
│       │   │   └── public_surface.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── klend/
│       │   ├── src/
│       │   │   ├── collateral/
│       │   │   │   ├── refresh.rs
│       │   │   │   └── snapshot.rs
│       │   │   ├── position_farm/
│       │   │   │   ├── layout.rs
│       │   │   │   └── metas.rs
│       │   │   ├── tests/
│       │   │   │   ├── klend.rs
│       │   │   │   ├── mod.rs
│       │   │   │   ├── pure_judgement.rs
│       │   │   │   ├── record_replay.rs
│       │   │   │   └── vendor_vectors.rs
│       │   │   ├── collateral.rs
│       │   │   ├── fixed.rs
│       │   │   ├── layout.rs
│       │   │   ├── lib.rs
│       │   │   ├── observed.rs
│       │   │   ├── position.rs
│       │   │   ├── position_borrow.rs
│       │   │   ├── position_core.rs
│       │   │   ├── position_deposit.rs
│       │   │   ├── position_farm.rs
│       │   │   ├── position_oracle.rs
│       │   │   ├── position_repay.rs
│       │   │   ├── position_risk.rs
│       │   │   ├── position_withdraw.rs
│       │   │   ├── query_read.rs
│       │   │   ├── read.rs
│       │   │   └── rpc.rs
│       │   ├── tests/
│       │   │   ├── position_support/
│       │   │   │   └── mod.rs
│       │   │   ├── contract.rs
│       │   │   ├── failure_injection.rs
│       │   │   ├── position_batch.rs
│       │   │   ├── position_borrow.rs
│       │   │   ├── position_core.rs
│       │   │   ├── position_deposit.rs
│       │   │   ├── position_farm.rs
│       │   │   ├── position_oracle.rs
│       │   │   ├── position_repay.rs
│       │   │   ├── position_risk.rs
│       │   │   ├── position_withdraw.rs
│       │   │   └── public_surface.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── metrics/
│       │   ├── src/
│       │   │   ├── tests/
│       │   │   │   ├── mod.rs
│       │   │   │   ├── pure_judgement.rs
│       │   │   │   └── record_replay.rs
│       │   │   ├── http.rs
│       │   │   ├── http_source.rs
│       │   │   ├── lib.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── contract.rs
│       │   │   ├── failure_injection.rs
│       │   │   ├── http_source.rs
│       │   │   ├── metrics.rs
│       │   │   └── public_surface.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── openssl-signer/
│       │   ├── src/
│       │   │   ├── control.rs
│       │   │   ├── key_store.rs
│       │   │   ├── lib.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── event_account.rs
│       │   │   ├── evm_key.rs
│       │   │   └── key_store.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── portfolio/
│       │   ├── src/
│       │   │   ├── tests/
│       │   │   │   ├── mod.rs
│       │   │   │   └── pure_judgement.rs
│       │   │   ├── http.rs
│       │   │   ├── json.rs
│       │   │   ├── lib.rs
│       │   │   ├── reader.rs
│       │   │   ├── task.rs
│       │   │   └── wire.rs
│       │   ├── tests/
│       │   │   ├── contract.rs
│       │   │   ├── failure_injection.rs
│       │   │   ├── portfolio.rs
│       │   │   ├── public_surface.rs
│       │   │   └── record_replay.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── rpc/
│       │   ├── src/
│       │   │   ├── exchange.rs
│       │   │   ├── lib.rs
│       │   │   ├── position_read.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── fixtures/
│       │   │   │   ├── position_scope_batch/
│       │   │   │   │   └── synthetic_batch.json
│       │   │   │   ├── account_info_found.json
│       │   │   │   ├── account_info_missing.json
│       │   │   │   ├── program_accounts_empty_complete.json
│       │   │   │   ├── program_accounts_page.json
│       │   │   │   └── program_accounts_truncated_empty.json
│       │   │   ├── contract.rs
│       │   │   ├── exchange.rs
│       │   │   ├── position_read.rs
│       │   │   ├── public_surface.rs
│       │   │   └── state_machine.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── scope/
│       │   ├── src/
│       │   │   ├── decode.rs
│       │   │   ├── layout.rs
│       │   │   ├── lib.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── fixtures/
│       │   │   │   └── synthetic_edges.json
│       │   │   ├── decode.rs
│       │   │   ├── public_surface.rs
│       │   │   └── state_machine.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── signer-client/
│       │   ├── src/
│       │   │   ├── client.rs
│       │   │   ├── lib.rs
│       │   │   └── protocol.rs
│       │   ├── tests/
│       │   │   ├── public_surface.rs
│       │   │   └── signer_client.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── solana-cctp/
│       │   ├── src/
│       │   │   ├── ata.rs
│       │   │   ├── event.rs
│       │   │   ├── fee.rs
│       │   │   ├── instruction.rs
│       │   │   ├── lib.rs
│       │   │   ├── message.rs
│       │   │   ├── program.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── public_surface.rs
│       │   │   ├── solana_cctp_ata.rs
│       │   │   ├── solana_cctp_codec.rs
│       │   │   ├── solana_cctp_event.rs
│       │   │   ├── solana_cctp_event_account.rs
│       │   │   └── solana_cctp_instruction.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── solana-tx/
│       │   ├── src/
│       │   │   ├── codec.rs
│       │   │   ├── compile.rs
│       │   │   ├── decode.rs
│       │   │   ├── lib.rs
│       │   │   ├── position.rs
│       │   │   ├── sign.rs
│       │   │   ├── task.rs
│       │   │   └── tests.rs
│       │   ├── tests/
│       │   │   ├── position_codec.rs
│       │   │   ├── public_surface.rs
│       │   │   └── vectors.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── store/
│       │   ├── src/
│       │   │   ├── tests/
│       │   │   │   ├── binding.rs
│       │   │   │   ├── mod.rs
│       │   │   │   └── pure_judgement.rs
│       │   │   ├── bridge.rs
│       │   │   ├── bridge_preview.rs
│       │   │   ├── lib.rs
│       │   │   ├── preview.rs
│       │   │   ├── setting.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── bridge_store.rs
│       │   │   ├── contract.rs
│       │   │   ├── failure_injection.rs
│       │   │   ├── preview_store.rs
│       │   │   ├── public_surface.rs
│       │   │   └── record_replay.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       ├── terminal/
│       │   ├── src/
│       │   │   ├── input/
│       │   │   │   └── tests.rs
│       │   │   ├── render/
│       │   │   │   ├── tests.rs
│       │   │   │   └── write.rs
│       │   │   ├── bridge_input.rs
│       │   │   ├── bridge_output.rs
│       │   │   ├── input.rs
│       │   │   ├── lib.rs
│       │   │   ├── position_input.rs
│       │   │   ├── position_output.rs
│       │   │   ├── render.rs
│       │   │   └── task.rs
│       │   ├── tests/
│       │   │   ├── bridge_cli.rs
│       │   │   ├── contract.rs
│       │   │   ├── failure_injection.rs
│       │   │   ├── position_cli.rs
│       │   │   ├── public_surface.rs
│       │   │   ├── record_replay.rs
│       │   │   └── write_projection.rs
│       │   ├── AGENTS.md
│       │   └── Cargo.toml
│       └── tx-submit/
│           ├── src/
│           │   ├── lib.rs
│           │   ├── position.rs
│           │   ├── rpc.rs
│           │   ├── task.rs
│           │   └── tests.rs
│           ├── tests/
│           │   ├── position_rpc.rs
│           │   └── public_surface.rs
│           ├── AGENTS.md
│           └── Cargo.toml
├── docs/
│   ├── signing/
│   │   ├── key-generation.md
│   │   ├── limits.md
│   │   ├── README.md
│   │   └── signer-host.md
│   ├── agent-plugin.md
│   ├── architecture.md
│   ├── bridge.md
│   ├── cli.md
│   ├── development.md
│   ├── getting-started.md
│   ├── knowledge-base-index.md
│   ├── position-output-migration.md
│   ├── position-scope.md
│   ├── position-stale-farm.md
│   ├── README.md
│   └── security.md
├── fixtures/
│   ├── bridge/
│   │   ├── iris/
│   │   │   └── attestations.json
│   │   ├── messages/
│   │   │   └── burn-messages.json
│   │   ├── profiles/
│   │   │   ├── arbitrum-one.json
│   │   │   ├── bindings.json
│   │   │   ├── ethereum-mainnet.json
│   │   │   └── solana-mainnet-beta.json
│   │   ├── proofs/
│   │   │   └── proofs.json
│   │   ├── quotes/
│   │   │   ├── cctp-quotes.json
│   │   │   └── fee-sources.json
│   │   ├── raw/
│   │   │   ├── iris-allowance.json
│   │   │   ├── iris-fees-0-5.json
│   │   │   ├── iris-fees-3-5.json
│   │   │   ├── iris-fees-5-0.json
│   │   │   └── iris-fees-5-3.json
│   │   ├── records/
│   │   │   └── transfer-records.json
│   │   ├── manifest.json
│   │   └── README.md
│   ├── iris-http/
│   │   ├── evidence/
│   │   │   └── mainnet-status-ready.json
│   │   ├── raw/
│   │   │   ├── attestation-pending.json
│   │   │   ├── attestation-ready.json
│   │   │   └── cloudflare-403-1010.txt
│   │   ├── manifest.json
│   │   └── README.md
│   ├── klend/
│   │   ├── collateral/
│   │   │   ├── existing-7u3.json
│   │   │   ├── existing-btu.json
│   │   │   ├── manifest.json
│   │   │   ├── no-obligation-7u3.json
│   │   │   ├── pda-vectors.json
│   │   │   ├── rounding-vectors.json
│   │   │   └── user-metadata.json
│   │   └── position/
│   │       ├── scope/
│   │       │   ├── actions/
│   │       │   │   └── t36_scope_actions.json
│   │       │   ├── cli/
│   │       │   │   └── manifest.json
│   │       │   ├── farm-cli/
│   │       │   │   ├── manifest.json
│   │       │   │   └── README.md
│   │       │   └── oracle/
│   │       │       └── t33_scope_vectors.json
│   │       ├── borrow.json
│   │       ├── common.json
│   │       ├── deposit.json
│   │       ├── layout.json
│   │       ├── repay.json
│   │       ├── risk.json
│   │       └── withdraw.json
│   ├── positions/
│   │   ├── contracts/
│   │   │   ├── manifest.json
│   │   │   ├── metrics-liquidity-pnl-2026-12-18.json
│   │   │   ├── metrics-obligation-pnl-2026-12-18.json
│   │   │   ├── metrics-strategy-metrics-2026-12-18.json
│   │   │   ├── metrics-vault-metrics-2026-12-18.json
│   │   │   ├── metrics-vault-pnl-2026-12-18.json
│   │   │   └── portfolio-wallet-2026-12-18.json
│   │   ├── scope-output/
│   │   │   └── simulated-simulation-only.json
│   │   ├── expected-event-sequences.json
│   │   ├── fault-table.json
│   │   ├── hand-calculated-vectors.json
│   │   ├── klend-deposit-timing.json
│   │   ├── public-deidentified-sample.json
│   │   └── synthetic-wallet-a.json
│   ├── rpc/
│   │   ├── evm-bridge-reconcile/
│   │   │   ├── raw/
│   │   │   │   ├── arbitrum-receipt-approve.json
│   │   │   │   ├── arbitrum-receipt-burn.json
│   │   │   │   ├── iris-messages-3-burn-pending.json
│   │   │   │   └── iris-messages-3-burn-ready.json
│   │   │   ├── records/
│   │   │   │   ├── approve-unknown.json
│   │   │   │   ├── burn-unknown.json
│   │   │   │   └── receive-failed-attested.json
│   │   │   ├── manifest.json
│   │   │   ├── README.md
│   │   │   └── vectors.json
│   │   ├── evm-bridge-submit/
│   │   │   ├── raw/
│   │   │   │   ├── arbitrum-gas-price-samples.json
│   │   │   │   ├── arbitrum-readonly-error.json
│   │   │   │   └── arbitrum-readonly-state.json
│   │   │   ├── manifest.json
│   │   │   └── vectors.json
│   │   ├── position-btu-mainnet/
│   │   │   ├── accounts.json
│   │   │   └── withdraw-100.json
│   │   ├── position-farm-mainnet/
│   │   │   ├── raw/
│   │   │   │   ├── farm-batch-capture.json
│   │   │   │   └── farm-batch-summary.json
│   │   │   ├── replay/
│   │   │   │   ├── borrow.json
│   │   │   │   ├── deposit.json
│   │   │   │   ├── README.md
│   │   │   │   ├── repay.json
│   │   │   │   └── withdraw.json
│   │   │   ├── expected-corrected.json
│   │   │   ├── manifest.json
│   │   │   └── README.md
│   │   ├── position-mainnet/
│   │   │   ├── cases/
│   │   │   │   ├── borrow_1000.json
│   │   │   │   ├── deposit_1000.json
│   │   │   │   ├── repay_1000.json
│   │   │   │   └── withdraw_1000.json
│   │   │   └── manifest.json
│   │   ├── position-scope-mainnet/
│   │   │   ├── cli/
│   │   │   │   ├── borrow.stderr.txt
│   │   │   │   ├── borrow.stdout.json
│   │   │   │   ├── deposit-collateral.stderr.txt
│   │   │   │   ├── deposit-collateral.stdout.json
│   │   │   │   ├── repay.stderr.txt
│   │   │   │   ├── repay.stdout.json
│   │   │   │   ├── withdraw-collateral.stderr.txt
│   │   │   │   └── withdraw-collateral.stdout.json
│   │   │   ├── replay/
│   │   │   │   ├── borrow.json
│   │   │   │   ├── deposit.json
│   │   │   │   ├── repay.json
│   │   │   │   └── withdraw.json
│   │   │   ├── expected-corrected.json
│   │   │   ├── independent-exploration-capture.json
│   │   │   ├── manifest.json
│   │   │   ├── README.md
│   │   │   └── scope-types-and-feed-decode.json
│   │   ├── solana-bridge-simulate/
│   │   │   ├── raw/
│   │   │   │   ├── simulate-program-error.json
│   │   │   │   ├── simulate-success.json
│   │   │   │   └── simulate-top-level-error.json
│   │   │   ├── manifest.json
│   │   │   └── README.md
│   │   ├── classification.json
│   │   ├── manifest.json
│   │   ├── position-script.json
│   │   └── scripted-responses.json
│   └── transactions/
│       ├── bridge-output.json
│       ├── manifest.json
│       ├── position-digest.json
│       ├── position-output.json
│       ├── position-wire.json
│       ├── signer-event-capability-v2.json
│       ├── signer-protocol-v2.json
│       └── vectors.json
├── plans/
│   ├── 20261217T1514Z-wallet-positions/
│   │   ├── amendments.md
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   ├── 20261218T1359Z-live-rpc-portfolio/
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   ├── 20261218T1825Z-withdraw-stake-transactions/
│   │   ├── amendments.md
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   ├── 20261225T1140Z-position-management/
│   │   ├── acceptance.md
│   │   ├── amendments.md
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   ├── 20261228T1258Z-cross-chain-bridge/
│   │   ├── acceptance.md
│   │   ├── amendments.md
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   ├── 20261230T1344Z-uniclaviger-migration-refactor/
│   │   ├── amendments.md
│   │   ├── architecture.md
│   │   ├── README.md
│   │   ├── requirements.md
│   │   └── tasks.md
│   └── README.md
├── scripts/
│   ├── validate-agent-plugin.py
│   ├── validate_bridge_fixtures.py
│   ├── validate_evm_reconcile_fixtures.py
│   ├── validate_evm_submit_fixtures.py
│   └── validate_iris_http_fixtures.py
├── skills/
│   ├── uniclaviger-account-binding/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-approve/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-burn/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-precheck/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-receive/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-resume/
│   │   └── SKILL.md
│   ├── uniclaviger-bridge-status/
│   │   └── SKILL.md
│   ├── uniclaviger-collateral/
│   │   └── SKILL.md
│   ├── uniclaviger-debt/
│   │   └── SKILL.md
│   ├── uniclaviger-install/
│   │   ├── scripts/
│   │   │   ├── install-skills.sh
│   │   │   └── install.sh
│   │   └── SKILL.md
│   ├── uniclaviger-portfolio/
│   │   └── SKILL.md
│   └── uniclaviger-signer/
│       ├── scripts/
│       │   └── keychain-unlock.py
│       └── SKILL.md
├── .gitignore
├── AGENTS.md
├── Cargo.lock
├── Cargo.toml
├── CHANGELOG.md
├── CODE_OF_CONDUCT.md
├── CONTRIBUTING.md
├── LICENSE
├── package.json
├── plugin.json
├── README.md
└── SECURITY.md
```
<!-- root-index:end -->
