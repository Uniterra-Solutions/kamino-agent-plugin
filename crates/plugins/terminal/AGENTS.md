# terminal

`uniclaviger-terminal` is the terminal interface layer: v2 position-management and cross-chain bridge argv parsing and strict input validation, endpoint resolution, text/JSON output projection (single `tx-output/v2`, independent `bridge-output/v1`, and query/binding `cli-output/v1`), exit codes, sensitive-string scanning, and terminal I/O task. Depends only on `kernel` and `data`; does no network or signing, makes no business decisions, and never parses transactions.

## Entries and contracts

- Public: `parse_position_argv`, `PositionParseOutcome`, `PositionReportProjectionTask`, `position_report_exit_code`, `OutputProjectionTask`, `WriteReportProjectionTask`/`WritePreviewProjectionTask`, `OutputWriteTask`, `terminal_task` state machine (`src/task.rs`); bridge `parse_bridge_argv`, `BridgeParseOutcome`, `BridgeExecutionMode`, `BridgeTransferLookup`, `BridgeCommandInput`, `ParsedBridgeCommand`, `BridgeReportProjectionTask`, `bridge_report_exit_code`, `bridge_help_text`.
- Position mode syntax: default is equivalent to `--simulate-only`; the only send grammar is the original command plus `--execute --confirm-digest <64 hex>`; `--yes`, TTY, stdin, environment authorization, old digest, mixed modes, unknown flags, and duplicate options are all rejected (exit 2, no fabricated report).
- Bridge syntax (`bridge_input.rs`): `routes`/`quote`/`prepare`/`approve`/`burn`/`status`/`resume`/`reattest`/`receive`; chains `ethereum-mainnet`/`arbitrum-one`/`solana-mainnet-beta` and only the four bidirectional native-USDC routes; canonical USDC amount `0 < amount <= 10000000` (≤6 decimals), fee bound `< amount`, Standard default / explicit Fast; status/resume/reattest lookups by transfer id or source chain tx hash/signature (+ optional destination/message id, multiple candidates require explicit selection); receive requires transfer id/destination/payer; approve requires EVM source + token/spender/amount. Write steps (`approve`/`burn`/`receive`) default to simulate-only and only accept `--execute --confirm-digest <64 hex>`; `--yes`/`-y`/`--confirm`/`--approve`, stdin/env authorization flags, single-flag/mixed modes, duplicates, unknown flags, and read-only command execute flags are rejected (exit 2 stderr-only, no output document/echo).
- Bridge endpoint policy (`bridge_input.rs`): independent per-endpoint flag > env > public default for Ethereum (`--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL`/`https://ethereum-rpc.publicnode.com`), Arbitrum (`--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL`/`https://arb1.arbitrum.io/rpc`), Iris (`--iris-url`/`UNICLAVIGER_IRIS_URL`/`https://iris-api.circle.com`); candidates trimmed, blank skipped, first non-blank invalid rejects (exit 2) with no fallback; bridge grammar rejects `--rpc-url`, `--solana-rpc-url`, `--config`, `--network`; Solana `UNICLAVIGER_RPC_URL` never participates in EVM/Iris resolution; `Debug` redacts endpoints; help text states public RPC disclosure/exact policy.
- Bridge output (`bridge_output.rs`): `bridge-output/v1` only (never `tx-output/v2`), text/JSON from the same sealed report; fields schemaVersion/command/stepResult/submitted(false|true|unknown)/transferStatus/transferId/route/mode/amount/quote/sourceTx/destinationTx/messageId/attestation/confirmationDigest/expiresAt/nextStep/error/warnings/missingReasons/observedAt; exact decimal strings, null fields paired with `missingReasons`, unknown facts with code+message, transfer status separate from step result, both transaction identities; exit 0 for valid query/partial or successful simulation/confirmed/completed/pending step with non-unknown submitted and no failure status, 1 for business failure/submit unknown, 2 syntax (stderr only); sensitive scan withholds key/seed/phrase/signed-transaction/socket/URL/credential material. Bridge parser/projection never parses transactions or makes business/risk decisions.
- Output: position status/exit codes map fixed (simulated/confirmed 0; other business states 1; syntax error 2); null fields always include `missingReasons`; a sensitive-content hit rejects the entire output. Old position/query input/output contracts and `tx-output/v2` are unchanged.
- **Generated branch-table status:** the `## Branches` study block below still covers the pre-bridge `position_input.rs`/`position_output.rs`/`render` sources only; it is stale for the F04 bridge additions (`bridge_input.rs`, `bridge_output.rs`, `lib.rs` exports). Re-running `manage-repo-knowledge-base` with `--diff` reports pending added candidates (278 at last scan). Do not hand-edit generated rows; refresh with the skill script, judge rows, then `--write --prune` and re-check `--diff`.
- The scanner does not expand this repository's `machine!`; tables retain main branches of argv parsing, report projection, and exit codes; deep render-format helpers have been pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B78` | Help) arm | value matches `Ok(Outcome::Help)`; arm yields `PositionParseOutcome::Help` | `Ok(Outcome::Help)` | `crates/plugins/terminal/src/position_input.rs:311` | a value like `Ok(Outcome::Help)` | impure ; partial: helper parse_inner |
| `B79` | Parsed arm | value matches `Ok(Outcome::Parsed(parsed))`; arm yields `PositionParseOutcome::Parsed(parsed)` | `Ok(Outcome::Parsed(parsed))` | `crates/plugins/terminal/src/position_input.rs:312` | a value like `Ok(Outcome::Parsed(parsed))` | impure ; partial: helper parse_inner |
| `B80` | Err arm | value matches `Err(message)`; arm yields `PositionParseOutcome::Syntax(PositionSyntaxError::new(message)), } }` | `Err(message)` | `crates/plugins/terminal/src/position_input.rs:313` | a value like `Err(message)` | impure ; partial: helper parse_inner |
| `B81` | argv first guard | when `argv.first().is_some_and(\|arg\| arg == "help") \|\| argv.iter().any(\|arg\| arg == "--help" \|\| arg == "-…` holds; caller receives `Ok(Outcome::Help)` | `argv.first().is_some_and(\|arg\| arg == "help")         \|\| argv.iter().any(\|arg\| arg == "--help" \|\| arg == "-h")` | `crates/plugins/terminal/src/position_input.rs:323` | input with `argv.first().is_some_and(\|arg\| arg == "help") \|\| argv.iter(…` true | impure ; partial: helper closure_expression |
| `B82` | argv is_empty guard | when `argv.is_empty()` holds; caller receives `Err("missing command")` | `argv.is_empty()` | `crates/plugins/terminal/src/position_input.rs:328` | input with `argv.is_empty()` true | pure |
| `B83` | index argv | when `index < argv.len()` holds; caller receives `Err("unsupported confirmation option")` | `index < argv.len()` | `crates/plugins/terminal/src/position_input.rs:349` | input with `index < argv.len()` true | pure |
| `B84` | "--json" arm | value matches `"--json"`; arm updates: json = true | `"--json"` | `crates/plugins/terminal/src/position_input.rs:352` | a value like `"--json"` | pure |
| `B85` | propagate error | when `mark(&mut seen, "--json")?` fails; the error from `mark(&mut seen, "--json")` is propagated | `mark(&mut seen, "--json")?` | `crates/plugins/terminal/src/position_input.rs:353` | dependency returns Err for `mark(&mut seen, "--json")?` | impure ; partial: helper mark |
| `B86` | "--simulate-only" arm | value matches `"--simulate-only"`; arm updates: simulate_only = true | `"--simulate-only"` | `crates/plugins/terminal/src/position_input.rs:356` | a value like `"--simulate-only"` | pure |
| `B87` | propagate error | when `mark(&mut seen, "--simulate-only")?` fails; the error from `mark(&mut seen, "--simulate-only")` is propagated | `mark(&mut seen, "--simulate-only")?` | `crates/plugins/terminal/src/position_input.rs:357` | dependency returns Err for `mark(&mut seen, "--simulate-only")?` | impure ; partial: helper mark |
| `B88` | "--execute" arm | value matches `"--execute"`; arm updates: execute = true | `"--execute"` | `crates/plugins/terminal/src/position_input.rs:360` | a value like `"--execute"` | pure |
| `B89` | propagate error | when `mark(&mut seen, "--execute")?` fails; the error from `mark(&mut seen, "--execute")` is propagated | `mark(&mut seen, "--execute")?` | `crates/plugins/terminal/src/position_input.rs:361` | dependency returns Err for `mark(&mut seen, "--execute")?` | impure ; partial: helper mark |
| `B90` | "--yes" arm | value matches `"--yes" \| "-y"`; arm yields `return Err("unsupported confirmation option"), "--all" => { mark(&mut seen, "--all")?; all_collater…` | `"--yes" \| "-y"` | `crates/plugins/terminal/src/position_input.rs:364` | a value like `"--yes" \| "-y"` | pure |
| `B91` | "--all" arm | value matches `"--all"`; arm updates: all_collateral = true | `"--all"` | `crates/plugins/terminal/src/position_input.rs:365` | a value like `"--all"` | pure |
| `B92` | propagate error | when `mark(&mut seen, "--all")?` fails; the error from `mark(&mut seen, "--all")` is propagated | `mark(&mut seen, "--all")?` | `crates/plugins/terminal/src/position_input.rs:366` | dependency returns Err for `mark(&mut seen, "--all")?` | impure ; partial: helper mark |
| `B93` | "--market" arm | value matches `"--market"`; arm updates: market = Some(take_value(argv, &mut index)?) | `"--market"` | `crates/plugins/terminal/src/position_input.rs:369` | a value like `"--market"` | pure |
| `B94` | propagate error | when `mark(&mut seen, "--market")?` fails; the error from `mark(&mut seen, "--market")` is propagated | `mark(&mut seen, "--market")?` | `crates/plugins/terminal/src/position_input.rs:370` | dependency returns Err for `mark(&mut seen, "--market")?` | impure ; partial: helper mark |
| `B95` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:371` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B96` | "--reserve" arm | value matches `"--reserve"`; arm updates: reserve = Some(take_value(argv, &mut index)?) | `"--reserve"` | `crates/plugins/terminal/src/position_input.rs:373` | a value like `"--reserve"` | pure |
| `B97` | propagate error | when `mark(&mut seen, "--reserve")?` fails; the error from `mark(&mut seen, "--reserve")` is propagated | `mark(&mut seen, "--reserve")?` | `crates/plugins/terminal/src/position_input.rs:374` | dependency returns Err for `mark(&mut seen, "--reserve")?` | impure ; partial: helper mark |
| `B98` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:375` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B99` | "--obligation" arm | value matches `"--obligation"`; arm updates: obligation = Some(take_value(argv, &mut index)?) | `"--obligation"` | `crates/plugins/terminal/src/position_input.rs:377` | a value like `"--obligation"` | pure |
| `B100` | propagate error | when `mark(&mut seen, "--obligation")?` fails; the error from `mark(&mut seen, "--obligation")` is propagated | `mark(&mut seen, "--obligation")?` | `crates/plugins/terminal/src/position_input.rs:378` | dependency returns Err for `mark(&mut seen, "--obligation")?` | impure ; partial: helper mark |
| `B101` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:379` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B102` | "--wallet" arm | value matches `"--wallet"`; arm updates: wallet = Some(take_value(argv, &mut index)?) | `"--wallet"` | `crates/plugins/terminal/src/position_input.rs:381` | a value like `"--wallet"` | pure |
| `B103` | propagate error | when `mark(&mut seen, "--wallet")?` fails; the error from `mark(&mut seen, "--wallet")` is propagated | `mark(&mut seen, "--wallet")?` | `crates/plugins/terminal/src/position_input.rs:382` | dependency returns Err for `mark(&mut seen, "--wallet")?` | impure ; partial: helper mark |
| `B104` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:383` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B105` | "--liquidity-base-units" arm | value matches `"--liquidity-base-units"`; arm updates: liquidity = Some(take_value(argv, &mut index)?) | `"--liquidity-base-units"` | `crates/plugins/terminal/src/position_input.rs:385` | a value like `"--liquidity-base-units"` | pure |
| `B106` | propagate error | when `mark(&mut seen, "--liquidity-base-units")?` fails; the error from `mark(&mut seen, "--liquidity-base-units")` is propagated | `mark(&mut seen, "--liquidity-base-units")?` | `crates/plugins/terminal/src/position_input.rs:386` | dependency returns Err for `mark(&mut seen, "--liquidity-base-units")?` | impure ; partial: helper mark |
| `B107` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:387` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B108` | "--collateral-base-units" arm | value matches `"--collateral-base-units"`; arm updates: collateral = Some(take_value(argv, &mut index)?) | `"--collateral-base-units"` | `crates/plugins/terminal/src/position_input.rs:389` | a value like `"--collateral-base-units"` | pure |
| `B109` | propagate error | when `mark(&mut seen, "--collateral-base-units")?` fails; the error from `mark(&mut seen, "--collateral-base-units")` is propagated | `mark(&mut seen, "--collateral-base-units")?` | `crates/plugins/terminal/src/position_input.rs:390` | dependency returns Err for `mark(&mut seen, "--collateral-base-units")?` | impure ; partial: helper mark |
| `B110` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:391` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B111` | "--confirm-digest" arm | value matches `"--confirm-digest"`; arm updates: confirm_digest = Some(take_value(argv, &mut index)?) | `"--confirm-digest"` | `crates/plugins/terminal/src/position_input.rs:393` | a value like `"--confirm-digest"` | pure |
| `B112` | propagate error | when `mark(&mut seen, "--confirm-digest")?` fails; the error from `mark(&mut seen, "--confirm-digest")` is propagated | `mark(&mut seen, "--confirm-digest")?` | `crates/plugins/terminal/src/position_input.rs:394` | dependency returns Err for `mark(&mut seen, "--confirm-digest")?` | impure ; partial: helper mark |
| `B113` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:395` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B114` | "--rpc-url" arm | value matches `"--rpc-url"`; arm updates: rpc_flag = Some(take_value(argv, &mut index)?) | `"--rpc-url"` | `crates/plugins/terminal/src/position_input.rs:397` | a value like `"--rpc-url"` | pure |
| `B115` | propagate error | when `mark(&mut seen, "--rpc-url")?` fails; the error from `mark(&mut seen, "--rpc-url")` is propagated | `mark(&mut seen, "--rpc-url")?` | `crates/plugins/terminal/src/position_input.rs:398` | dependency returns Err for `mark(&mut seen, "--rpc-url")?` | impure ; partial: helper mark |
| `B116` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:399` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B117` | "--config" arm | value matches `"--config"`; arm updates: config_id = Some(value) | `"--config"` | `crates/plugins/terminal/src/position_input.rs:401` | a value like `"--config"` | pure |
| `B118` | propagate error | when `mark(&mut seen, "--config")?` fails; the error from `mark(&mut seen, "--config")` is propagated | `mark(&mut seen, "--config")?` | `crates/plugins/terminal/src/position_input.rs:402` | dependency returns Err for `mark(&mut seen, "--config")?` | impure ; partial: helper mark |
| `B119` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:403` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B120` | value is_empty guard | when `value.is_empty()` holds; caller receives `Err("configuration id must not be empty")` | `value.is_empty()` | `crates/plugins/terminal/src/position_input.rs:404` | input with `value.is_empty()` true | impure ; partial: external read value |
| `B121` | "--network" arm | value matches `"--network"`; caller receives `Err("only mainnet-beta is supported")` | `"--network"` | `crates/plugins/terminal/src/position_input.rs:409` | a value like `"--network"` | pure |
| `B122` | propagate error | when `mark(&mut seen, "--network")?` fails; the error from `mark(&mut seen, "--network")` is propagated | `mark(&mut seen, "--network")?` | `crates/plugins/terminal/src/position_input.rs:410` | dependency returns Err for `mark(&mut seen, "--network")?` | impure ; partial: helper mark |
| `B123` | propagate error | when `take_value(argv, &mut index)?` fails; the error from `take_value(argv, &mut index)` is propagated | `take_value(argv, &mut index)?` | `crates/plugins/terminal/src/position_input.rs:411` | dependency returns Err for `take_value(argv, &mut index)?` | impure ; partial: helper take_value |
| `B124` | propagate error | when `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` fails; the error from `Network::from_str(&value).map_err(\|_\| "unsupported network …` is propagated | `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` | `crates/plugins/terminal/src/position_input.rs:412` | dependency returns Err for `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` | impure ; partial: helper closure_expression |
| `B125` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `Err("only mainnet-beta is supported")` | `network != Network::MainnetBeta` | `crates/plugins/terminal/src/position_input.rs:413` | input with `network != Network::MainnetBeta` true | pure |
| `B126` | "--version" arm | value matches `"--version" \| "-V" \| "version"`; arm yields `return Err("unsupported option")` | `"--version" \| "-V" \| "version"` | `crates/plugins/terminal/src/position_input.rs:417` | a value like `"--version" \| "-V" \| "version"` | pure |
| `B127` | pattern arm | value matches `_ if arg.starts_with('-')`; arm yields `return Err("unsupported option")` | `_ if arg.starts_with('-')` | `crates/plugins/terminal/src/position_input.rs:418` | a value like `_ if arg.starts_with('-')` | pure |
| `B128` | default arm | value matches `_`; arm updates: command_text = Some(arg) | `_` | `crates/plugins/terminal/src/position_input.rs:419` | a value like `_` | pure |
| `B129` | command_text is_some guard | when `command_text.is_some()` holds; caller receives `Err("unexpected extra argument")` | `command_text.is_some()` | `crates/plugins/terminal/src/position_input.rs:420` | input with `command_text.is_some()` true | pure |
| `B130` | arg deposit guard | when `!matches!( arg, "deposit-collateral" \| "withdraw-collateral" \| "repay" \| "borrow" )` holds; caller receives `Err("unsupported command")` | `!matches!(                     arg,                     "deposit-collateral" \| "withdraw-collateral" \| "repay" \| "borrow"                 )` | `crates/plugins/terminal/src/position_input.rs:423` | input with `!matches!( arg, "deposit-collateral" \| "withdraw-collateral…` true | impure ; partial: helper matches! |
| `B131` | propagate error | when `command_text.ok_or("missing command")?` fails; the error from `command_text.ok_or("missing command")` is propagated | `command_text.ok_or("missing command")?` | `crates/plugins/terminal/src/position_input.rs:437` | dependency returns Err for `command_text.ok_or("missing command")?` | impure ; partial: helper ok_or |
| `B132` | "deposit-collateral" arm | value matches `"deposit-collateral"`; arm yields `Command::DepositCollateral, "withdraw-collateral" => Command::WithdrawCollateral, "repay" => Comman…` | `"deposit-collateral"` | `crates/plugins/terminal/src/position_input.rs:438` | a value like `"deposit-collateral"` | impure ; partial: helper ok_or |
| `B133` | "withdraw-collateral" arm | value matches `"withdraw-collateral"`; arm yields `Command::WithdrawCollateral, "repay" => Command::Repay, "borrow" => Command::Borrow` | `"withdraw-collateral"` | `crates/plugins/terminal/src/position_input.rs:439` | a value like `"withdraw-collateral"` | impure ; partial: helper ok_or |
| `B134` | "repay" arm | value matches `"repay"`; arm yields `Command::Repay, "borrow" => Command::Borrow` | `"repay"` | `crates/plugins/terminal/src/position_input.rs:440` | a value like `"repay"` | impure ; partial: helper ok_or |
| `B135` | "borrow" arm | value matches `"borrow"`; arm yields `Command::Borrow` | `"borrow"` | `crates/plugins/terminal/src/position_input.rs:441` | a value like `"borrow"` | impure ; partial: helper ok_or |
| `B136` | default arm | value matches `_`; arm yields `return Err("unsupported command"), }; let action = match command` | `_` | `crates/plugins/terminal/src/position_input.rs:442` | a value like `_` | impure ; partial: helper ok_or |
| `B137` | DepositCollateral arm | value matches `Command::DepositCollateral`; caller receives `Err("deposit-collateral accepts only --liquidity-base-units")` | `Command::DepositCollateral` | `crates/plugins/terminal/src/position_input.rs:446` | a value like `Command::DepositCollateral` | pure |
| `B138` | collateral is_some guard | when `collateral.is_some() \|\| all_collateral` holds; caller receives `Err("deposit-collateral accepts only --liquidity-base-units")` | `collateral.is_some() \|\| all_collateral` | `crates/plugins/terminal/src/position_input.rs:447` | input with `collateral.is_some() \|\| all_collateral` true | pure |
| `B139` | propagate error | when `liquidity .as_deref() .ok_or("deposit-collateral requires --liquidity-base-units")?` fails; the error from `liquidity .as_deref() .ok_or("deposit-collateral requires -…` is propagated | `liquidity                 .as_deref()                 .ok_or("deposit-collateral requires --liquidity-base-units")?` | `crates/plugins/terminal/src/position_input.rs:450` | dependency returns Err for `liquidity .as_deref() .ok_or("deposit-collateral requires --liquidity…` | impure ; partial: helper as_deref |
| `B140` | propagate error | when `LiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` fails; the error from `LiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquid…` is propagated | `LiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` | `crates/plugins/terminal/src/position_input.rs:454` | dependency returns Err for `LiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity base u…` | impure ; partial: external read text |
| `B141` | WithdrawCollateral arm | value matches `Command::WithdrawCollateral`; caller receives `Err("withdraw-collateral accepts only --collateral-base-units or --all")` | `Command::WithdrawCollateral` | `crates/plugins/terminal/src/position_input.rs:457` | a value like `Command::WithdrawCollateral` | pure |
| `B142` | liquidity is_some guard | when `liquidity.is_some()` holds; caller receives `Err("withdraw-collateral accepts only --collateral-base-units or --all")` | `liquidity.is_some()` | `crates/plugins/terminal/src/position_input.rs:458` | input with `liquidity.is_some()` true | pure |
| `B143` | pattern arm | value matches `(Some(_), true)`; arm yields `return Err("use either --collateral-base-units or --all"), (Some(text), false) => { let amount = Co…` | `(Some(_), true)` | `crates/plugins/terminal/src/position_input.rs:462` | a value like `(Some(_), true)` | impure ; partial: helper as_deref |
| `B144` | pattern arm | value matches `(Some(text), false)`; enters this arm and continues | `(Some(text), false)` | `crates/plugins/terminal/src/position_input.rs:463` | a value like `(Some(text), false)` | impure ; partial: helper as_deref |
| `B145` | propagate error | when `CollateralN::parse_decimal(text) .map_err(\|_\| "invalid collateral base units")?` fails; the error from `CollateralN::parse_decimal(text) .map_err(\|_\| "invalid coll…` is propagated | `CollateralN::parse_decimal(text)                         .map_err(\|_\| "invalid collateral base units")?` | `crates/plugins/terminal/src/position_input.rs:464` | dependency returns Err for `CollateralN::parse_decimal(text) .map_err(\|_\| "invalid collateral bas…` | impure ; partial: external read text |
| `B146` | pattern arm | value matches `(None, true)`; arm yields `PositionAction::withdraw_all(), (None, false) => { return Err("withdraw-collateral requires --colla…` | `(None, true)` | `crates/plugins/terminal/src/position_input.rs:468` | a value like `(None, true)` | impure ; partial: helper as_deref |
| `B147` | pattern arm | value matches `(None, false)`; caller receives `Err("withdraw-collateral requires --collateral-base-units or --all")` | `(None, false)` | `crates/plugins/terminal/src/position_input.rs:469` | a value like `(None, false)` | impure ; partial: helper as_deref |
| `B148` | Repay arm | value matches `Command::Repay`; caller receives `Err("repay accepts only --liquidity-base-units")` | `Command::Repay` | `crates/plugins/terminal/src/position_input.rs:474` | a value like `Command::Repay` | pure |
| `B149` | collateral is_some guard | when `collateral.is_some() \|\| all_collateral` holds; caller receives `Err("repay accepts only --liquidity-base-units")` | `collateral.is_some() \|\| all_collateral` | `crates/plugins/terminal/src/position_input.rs:475` | input with `collateral.is_some() \|\| all_collateral` true | pure |
| `B150` | propagate error | when `liquidity .as_deref() .ok_or("repay requires --liquidity-base-units")?` fails; the error from `liquidity .as_deref() .ok_or("repay requires --liquidity-ba…` is propagated | `liquidity                 .as_deref()                 .ok_or("repay requires --liquidity-base-units")?` | `crates/plugins/terminal/src/position_input.rs:478` | dependency returns Err for `liquidity .as_deref() .ok_or("repay requires --liquidity-base-units")?` | impure ; partial: helper as_deref |
| `B151` | propagate error | when `LiquidityCap::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` fails; the error from `LiquidityCap::parse_decimal(text).map_err(\|_\| "invalid liqu…` is propagated | `LiquidityCap::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` | `crates/plugins/terminal/src/position_input.rs:482` | dependency returns Err for `LiquidityCap::parse_decimal(text).map_err(\|_\| "invalid liquidity base…` | impure ; partial: external read text |
| `B152` | Borrow arm | value matches `Command::Borrow`; caller receives `Err("borrow accepts only --liquidity-base-units")` | `Command::Borrow` | `crates/plugins/terminal/src/position_input.rs:485` | a value like `Command::Borrow` | pure |
| `B153` | collateral is_some guard | when `collateral.is_some() \|\| all_collateral` holds; caller receives `Err("borrow accepts only --liquidity-base-units")` | `collateral.is_some() \|\| all_collateral` | `crates/plugins/terminal/src/position_input.rs:486` | input with `collateral.is_some() \|\| all_collateral` true | pure |
| `B154` | propagate error | when `liquidity .as_deref() .ok_or("borrow requires --liquidity-base-units")?` fails; the error from `liquidity .as_deref() .ok_or("borrow requires --liquidity-b…` is propagated | `liquidity                 .as_deref()                 .ok_or("borrow requires --liquidity-base-units")?` | `crates/plugins/terminal/src/position_input.rs:489` | dependency returns Err for `liquidity .as_deref() .ok_or("borrow requires --liquidity-base-units"…` | impure ; partial: helper as_deref |
| `B155` | propagate error | when `NetLiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` fails; the error from `NetLiquidityN::parse_decimal(text).map_err(\|_\| "invalid liq…` is propagated | `NetLiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity base units")?` | `crates/plugins/terminal/src/position_input.rs:493` | dependency returns Err for `NetLiquidityN::parse_decimal(text).map_err(\|_\| "invalid liquidity bas…` | impure ; partial: helper closure_expression |
| `B156` | Some arm | value matches `Some(text)`; enters this arm and continues | `Some(text)` | `crates/plugins/terminal/src/position_input.rs:499` | a value like `Some(text)` | impure ; partial: helper as_deref |
| `B157` | propagate error | when `ConfirmationDigest::parse_hex(text).map_err(\|_\| "invalid confirmation digest")?` fails; the error from `ConfirmationDigest::parse_hex(text).map_err(\|_\| "invalid co…` is propagated | `ConfirmationDigest::parse_hex(text).map_err(\|_\| "invalid confirmation digest")?` | `crates/plugins/terminal/src/position_input.rs:500` | dependency returns Err for `ConfirmationDigest::parse_hex(text).map_err(\|_\| "invalid confirmation…` | impure ; partial: helper closure_expression |
| `B158` | None arm | value matches `None`; arm yields `None, }; let mode = match (simulate_only, execute, digest) { (true, true, _) => return Err("cannot …` | `None` | `crates/plugins/terminal/src/position_input.rs:502` | a value like `None` | impure ; partial: helper as_deref |
| `B159` | pattern arm | value matches `(true, true, _)`; arm yields `return Err("cannot mix --simulate-only with --execute"), (true, false, Some(_)) => return Err("cann…` | `(true, true, _)` | `crates/plugins/terminal/src/position_input.rs:505` | a value like `(true, true, _)` | pure |
| `B160` | pattern arm | value matches `(true, false, Some(_))`; arm yields `return Err("cannot mix --simulate-only with --confirm-digest"), (false, true, None) => return Err("…` | `(true, false, Some(_))` | `crates/plugins/terminal/src/position_input.rs:506` | a value like `(true, false, Some(_))` | pure |
| `B161` | pattern arm | value matches `(false, true, None)`; arm yields `return Err("--execute requires --confirm-digest"), (false, false, Some(_)) => return Err("--confirm…` | `(false, true, None)` | `crates/plugins/terminal/src/position_input.rs:507` | a value like `(false, true, None)` | pure |
| `B162` | pattern arm | value matches `(false, false, Some(_))`; arm yields `return Err("--confirm-digest requires --execute"), (false, true, Some(digest)) => PositionMode::Exe…` | `(false, false, Some(_))` | `crates/plugins/terminal/src/position_input.rs:508` | a value like `(false, false, Some(_))` | pure |
| `B163` | pattern arm | value matches `(false, true, Some(digest))`; arm yields `PositionMode::Execute(digest), (false, false, None) \| (true, false, None) => PositionMode::Simulate…` | `(false, true, Some(digest))` | `crates/plugins/terminal/src/position_input.rs:509` | a value like `(false, true, Some(digest))` | pure |
| `B164` | pattern arm | value matches `(false, false, None) \| (true, false, None)`; arm yields `PositionMode::Simulate, }; let market = parse_account(market, "missing --market", "invalid market a…` | `(false, false, None) \| (true, false, None)` | `crates/plugins/terminal/src/position_input.rs:510` | a value like `(false, false, None) \| (true, false, None)` | pure |
| `B165` | propagate error | when `parse_account(market, "missing --market", "invalid market account")?` fails; the error from `parse_account(market, "missing --market", "invalid market a…` is propagated | `parse_account(market, "missing --market", "invalid market account")?` | `crates/plugins/terminal/src/position_input.rs:513` | dependency returns Err for `parse_account(market, "missing --market", "invalid market account")?` | impure ; partial: helper parse_account |
| `B166` | propagate error | when `parse_account(reserve, "missing --reserve", "invalid reserve account")?` fails; the error from `parse_account(reserve, "missing --reserve", "invalid reserv…` is propagated | `parse_account(reserve, "missing --reserve", "invalid reserve account")?` | `crates/plugins/terminal/src/position_input.rs:514` | dependency returns Err for `parse_account(reserve, "missing --reserve", "invalid reserve account"…` | impure ; partial: helper parse_account |
| `B167` | Some arm | value matches `Some(text)`; enters this arm and continues | `Some(text)` | `crates/plugins/terminal/src/position_input.rs:516` | a value like `Some(text)` | pure |
| `B168` | propagate error | when `WalletAddress::parse(&text).map_err(\|_\| "invalid obligation account")?` fails; the error from `WalletAddress::parse(&text).map_err(\|_\| "invalid obligation…` is propagated | `WalletAddress::parse(&text).map_err(\|_\| "invalid obligation account")?` | `crates/plugins/terminal/src/position_input.rs:517` | dependency returns Err for `WalletAddress::parse(&text).map_err(\|_\| "invalid obligation account")?` | impure ; partial: helper closure_expression |
| `B169` | None arm | value matches `None`; arm yields `None, }; let wallet = parse_wallet(wallet)?; let scope = Scope::new(` | `None` | `crates/plugins/terminal/src/position_input.rs:520` | a value like `None` | pure |
| `B170` | propagate error | when `parse_wallet(wallet)?` fails; the error from `parse_wallet(wallet)` is propagated | `parse_wallet(wallet)?` | `crates/plugins/terminal/src/position_input.rs:522` | dependency returns Err for `parse_wallet(wallet)?` | impure ; partial: helper parse_wallet |
| `B171` | propagate error | when `PositionRequest::new(scope, wallet, market, obligation, reserve, action, mode) .map_err(\|_\| "invali…` fails; the error from `PositionRequest::new(scope, wallet, market, obligation, res…` is propagated | `PositionRequest::new(scope, wallet, market, obligation, reserve, action, mode)         .map_err(\|_\| "invalid position request")?` | `crates/plugins/terminal/src/position_input.rs:527` | dependency returns Err for `PositionRequest::new(scope, wallet, market, obligation, reserve, acti…` | impure ; partial: helper closure_expression |
| `B172` | propagate error | when `resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)?` fails; the error from `resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)` is propagated | `resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)?` | `crates/plugins/terminal/src/position_input.rs:529` | dependency returns Err for `resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)?` | impure ; partial: helper as_deref |
| `B173` | json guard | when `json` holds; takes this branch and continues with the branch result | `json` | `crates/plugins/terminal/src/position_input.rs:533` | input with `json` true | pure |
| `B174` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(json)` | `crates/plugins/terminal/src/position_input.rs:535` | input that matches none of the earlier predicates | pure |
| `B175` | Text arm | value matches `OutputMode::Text`; arm updates: flow = advance_projection(flow, output_projection_flow::Event::RenderText) | `OutputMode::Text` | `crates/plugins/terminal/src/position_output.rs:40` | a value like `OutputMode::Text` | pure |
| `B176` | Json arm | value matches `OutputMode::Json`; arm updates: flow = advance_projection(flow, output_projection_flow::Event::RenderJson) | `OutputMode::Json` | `crates/plugins/terminal/src/position_output.rs:44` | a value like `OutputMode::Json` | pure |
| `B177` | contains_sensitive_material content gua… | when `contains_sensitive_material(&content)` holds; caller receives `ProcessResult::Refused(SafeError::new( SafeErrorCode::SensitiveInput, "output withheld: sens…` | `contains_sensitive_material(&content)` | `crates/plugins/terminal/src/position_output.rs:50` | input with `contains_sensitive_material(&content)` true | impure ; partial: helper contains_sensitive_material |
| `B178` | Confirmed arm | value matches `PositionStatus::Simulated \| PositionStatus::Confirmed`; arm yields `0, PositionStatus::Refused \| PositionStatus::SimulationFailed \| PositionStatus::NeedsPreview` | `PositionStatus::Simulated \| PositionStatus::Confirmed` | `crates/plugins/terminal/src/position_output.rs:65` | a value like `PositionStatus::Simulated \| PositionStatus::Confirmed` | impure ; partial: helper status |
| `B179` | Unknown arm | value matches `PositionStatus::Refused \| PositionStatus::SimulationFailed \| PositionStatus::NeedsPreview…`; enters this arm and continues | `PositionStatus::Refused         \| PositionStatus::SimulationFailed         \| PositionStatus::NeedsPreview         \| PositionStatus::Failed         \| PositionStatus::Rejected         \| PositionStatus::Unknown` | `crates/plugins/terminal/src/position_output.rs:66` | a value like `PositionStatus::Refused \| PositionStatus::SimulationFailed …` | impure ; partial: helper status |
| `B223` | report accounts guard | when `report.accounts().is_empty()` holds; takes this branch and continues with the branch result | `report.accounts().is_empty()` | `crates/plugins/terminal/src/position_output.rs:668` | input with `report.accounts().is_empty()` true | impure ; partial: helper accounts |
| `B224` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.accounts().is_empty())` | `crates/plugins/terminal/src/position_output.rs:673` | input that matches none of the earlier predicates | impure ; partial: helper accounts |
| `B225` | report rent guard | when `report.rent().is_empty()` holds; arm yields `format!("Rent: none ({reason})"), None => "Rent: none".to_string()` | `report.rent().is_empty()` | `crates/plugins/terminal/src/position_output.rs:694` | input with `report.rent().is_empty()` true | impure ; partial: helper rent |
| `B226` | Some arm | value matches `Some(reason)`; arm yields `format!("Rent: none ({reason})")` | `Some(reason)` | `crates/plugins/terminal/src/position_output.rs:696` | a value like `Some(reason)` | impure ; partial: helper missing_reason |
| `B227` | None arm | value matches `None`; arm yields `"Rent: none".to_string(), }); } else { push(format!("Rent: {}", report.rent().len()));` | `None` | `crates/plugins/terminal/src/position_output.rs:697` | a value like `None` | impure ; partial: helper missing_reason |
| `B228` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.rent().is_empty())` | `crates/plugins/terminal/src/position_output.rs:699` | input that matches none of the earlier predicates | impure ; partial: helper rent |
| `B229` | report warnings guard | when `report.warnings().is_empty()` holds; takes this branch and continues with the branch result | `report.warnings().is_empty()` | `crates/plugins/terminal/src/position_output.rs:726` | input with `report.warnings().is_empty()` true | impure ; partial: helper warnings |
| `B230` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.warnings().is_empty())` | `crates/plugins/terminal/src/position_output.rs:728` | input that matches none of the earlier predicates | impure ; partial: helper warnings |
| `B231` | report missing_reasons guard | when `report.missing_reasons().is_empty()` holds; takes this branch and continues with the branch result | `report.missing_reasons().is_empty()` | `crates/plugins/terminal/src/position_output.rs:766` | input with `report.missing_reasons().is_empty()` true | impure ; partial: helper missing_reasons |
| `B232` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.missing_reasons().is_empty())` | `crates/plugins/terminal/src/position_output.rs:768` | input that matches none of the earlier predicates | impure ; partial: helper missing_reasons |
| `B527` | Some arm | value matches `Some(key)`; arm yields `format!("Signer public key: {}", key.as_str())` | `Some(key)` | `crates/plugins/terminal/src/render/write.rs:579` | a value like `Some(key)` | impure ; partial: helper signer_public_key |
| `B528` | None arm | value matches `None`; arm yields `"Signer public key: unknown".to_string(), }, ); push(&mut out, format!("Market: {}", report.market(…` | `None` | `crates/plugins/terminal/src/render/write.rs:580` | a value like `None` | impure ; partial: helper signer_public_key |
| `B529` | Some arm | value matches `Some(id)`; arm yields `format!("Obligation: {}", id.as_str())` | `Some(id)` | `crates/plugins/terminal/src/render/write.rs:587` | a value like `Some(id)` | impure ; partial: helper obligation |
| `B530` | None arm | value matches `None`; arm yields `"Obligation: none".to_string(), }, ); push(&mut out, format!("Reserve: {}", report.reserve().as_str…` | `None` | `crates/plugins/terminal/src/render/write.rs:588` | a value like `None` | impure ; partial: helper obligation |
| `B531` | LiquidityBaseUnits arm | value matches `AmountSpec::LiquidityBaseUnits(value)`; arm yields `push( &mut out, format!( "Amount: {value} liquidity base units ({} tokens)"` | `AmountSpec::LiquidityBaseUnits(value)` | `crates/plugins/terminal/src/render/write.rs:605` | a value like `AmountSpec::LiquidityBaseUnits(value)` | impure ; partial: helper amount |
| `B532` | CollateralBaseUnits arm | value matches `AmountSpec::CollateralBaseUnits(value)`; arm yields `push( &mut out, format!( "Amount: {value} collateral base units ({} cTokens)"` | `AmountSpec::CollateralBaseUnits(value)` | `crates/plugins/terminal/src/render/write.rs:612` | a value like `AmountSpec::CollateralBaseUnits(value)` | impure ; partial: helper amount |
| `B533` | AllCollateral arm | value matches `AmountSpec::AllCollateral`; arm yields `push(&mut out, "Amount: all collateral".to_string()), } if let Some(quote) = report.quote() { match…` | `AmountSpec::AllCollateral` | `crates/plugins/terminal/src/render/write.rs:619` | a value like `AmountSpec::AllCollateral` | impure ; partial: helper amount |
| `B534` | quote report guard | when `let Some(quote) = report.quote()` holds; takes this branch and continues with the branch result | `let Some(quote) = report.quote()` | `crates/plugins/terminal/src/render/write.rs:621` | input with `let Some(quote) = report.quote()` true | impure ; partial: helper quote |
| `B535` | Deposit arm | value matches `CollateralQuote::Deposit { requested_liquidity, actual_liquidity, minted_collateral, liqu…`; enters this arm and continues | `CollateralQuote::Deposit {                 requested_liquidity,                 actual_liquidity,                 minted_collateral,                 liquidity_decimals,                 collateral_decimals,                 bounds,             }` | `crates/plugins/terminal/src/render/write.rs:623` | a value like `CollateralQuote::Deposit { requested_liquidity, actual_liqu…` | impure ; partial: external read quote |
| `B536` | Withdraw arm | value matches `CollateralQuote::Withdraw { collateral, expected_liquidity, liquidity_decimals, collatera…`; enters this arm and continues | `CollateralQuote::Withdraw {                 collateral,                 expected_liquidity,                 liquidity_decimals,                 collateral_decimals,                 bounds,                 projected_ltv,                 projected_health,                 closes_obligation,             }` | `crates/plugins/terminal/src/render/write.rs:641` | a value like `CollateralQuote::Withdraw { collateral, expected_liquidity,…` | impure ; partial: external read quote |
| `B537` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(let Some(quote) = report.quote())` | `crates/plugins/terminal/src/render/write.rs:669` | input that matches none of the earlier predicates | impure ; partial: helper quote |
| `B538` | Existing arm | value matches `WriteObligationAction::Existing { address }`; arm yields `push( &mut out, format!("Obligation action: existing {}", address.as_str()), )` | `WriteObligationAction::Existing { address }` | `crates/plugins/terminal/src/render/write.rs:673` | a value like `WriteObligationAction::Existing { address }` | impure ; partial: helper obligation_action |
| `B539` | Created arm | value matches `WriteObligationAction::Created { pda, tag, id, created_user_metadata, rent_lamports, }`; enters this arm and continues | `WriteObligationAction::Created {             pda,             tag,             id,             created_user_metadata,             rent_lamports,         }` | `crates/plugins/terminal/src/render/write.rs:677` | a value like `WriteObligationAction::Created { pda, tag, id, created_user…` | impure ; partial: helper obligation_action |
| `B540` | Some arm | value matches `Some(id)`; arm yields `format!("Created obligation: {}", id.as_str())` | `Some(id)` | `crates/plugins/terminal/src/render/write.rs:694` | a value like `Some(id)` | impure ; partial: helper created_obligation |
| `B541` | None arm | value matches `None`; arm yields `"Created obligation: none".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:695` | a value like `None` | impure ; partial: helper created_obligation |
| `B542` | report rent guard | when `report.rent().is_empty()` holds; takes this branch and continues with the branch result | `report.rent().is_empty()` | `crates/plugins/terminal/src/render/write.rs:702` | input with `report.rent().is_empty()` true | impure ; partial: helper rent |
| `B543` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.rent().is_empty())` | `crates/plugins/terminal/src/render/write.rs:704` | input that matches none of the earlier predicates | impure ; partial: helper rent |
| `B544` | Some arm | value matches `Some(fee)`; arm yields `format!("Fee (lamports): {fee}")` | `Some(fee)` | `crates/plugins/terminal/src/render/write.rs:725` | a value like `Some(fee)` | impure ; partial: helper fee_lamports |
| `B545` | None arm | value matches `None`; arm yields `"Fee (lamports): unknown".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:726` | a value like `None` | impure ; partial: helper fee_lamports |
| `B546` | Some arm | value matches `Some(digest)`; arm yields `format!("Preview digest: {}", digest.to_hex())` | `Some(digest)` | `crates/plugins/terminal/src/render/write.rs:732` | a value like `Some(digest)` | impure ; partial: helper preview_digest |
| `B547` | None arm | value matches `None`; arm yields `"Preview digest: none".to_string(), }, ); push(&mut out, format!("Attempt: {}", report.attempt()));` | `None` | `crates/plugins/terminal/src/render/write.rs:733` | a value like `None` | impure ; partial: helper preview_digest |
| `B548` | Some arm | value matches `Some(signature)`; arm yields `format!("Signature: {}", signature.to_base58())` | `Some(signature)` | `crates/plugins/terminal/src/render/write.rs:744` | a value like `Some(signature)` | impure ; partial: helper signature |
| `B549` | None arm | value matches `None`; arm yields `"Signature: none".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:745` | a value like `None` | impure ; partial: helper signature |
| `B550` | Some arm | value matches `Some(slot)`; arm yields `format!("Slot: {}", slot.get())` | `Some(slot)` | `crates/plugins/terminal/src/render/write.rs:751` | a value like `Some(slot)` | impure ; partial: helper slot |
| `B551` | None arm | value matches `None`; arm yields `"Slot: unknown".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:752` | a value like `None` | impure ; partial: helper slot |
| `B552` | Some arm | value matches `Some(time)`; arm yields `format!("Confirmed at: {}", format_timestamp(time))` | `Some(time)` | `crates/plugins/terminal/src/render/write.rs:758` | a value like `Some(time)` | impure ; partial: helper confirmed_at |
| `B553` | None arm | value matches `None`; arm yields `"Confirmed at: unknown".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:759` | a value like `None` | impure ; partial: helper confirmed_at |
| `B554` | Some arm | value matches `Some(time)`; arm yields `format!("Expires at: {}", format_timestamp(time))` | `Some(time)` | `crates/plugins/terminal/src/render/write.rs:765` | a value like `Some(time)` | impure ; partial: helper expires_at |
| `B555` | None arm | value matches `None`; arm yields `"Expires at: unknown".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:766` | a value like `None` | impure ; partial: helper expires_at |
| `B556` | report issues guard | when `report.issues().is_empty()` holds; takes this branch and continues with the branch result | `report.issues().is_empty()` | `crates/plugins/terminal/src/render/write.rs:773` | input with `report.issues().is_empty()` true | impure ; partial: helper issues |
| `B557` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(report.issues().is_empty())` | `crates/plugins/terminal/src/render/write.rs:775` | input that matches none of the earlier predicates | impure ; partial: helper issues |
| `B558` | Some arm | value matches `Some(action)`; arm yields `format!("Next action: {action}")` | `Some(action)` | `crates/plugins/terminal/src/render/write.rs:792` | a value like `Some(action)` | impure ; partial: helper next_action |
| `B559` | None arm | value matches `None`; arm yields `"Next action: none".to_string(), }, ); push(` | `None` | `crates/plugins/terminal/src/render/write.rs:793` | a value like `None` | impure ; partial: helper next_action |
| `B560` | Some arm | value matches `Some(code)`; arm yields `format!("Error code: {}", code.as_str())` | `Some(code)` | `crates/plugins/terminal/src/render/write.rs:799` | a value like `Some(code)` | impure ; partial: helper error_code |
| `B561` | None arm | value matches `None`; arm yields `"Error code: none".to_string(), }, ); out` | `None` | `crates/plugins/terminal/src/render/write.rs:800` | a value like `None` | impure ; partial: helper error_code |

## Selection paths

```mermaid
flowchart TD
  E0(["terminal::parse_position_argv"])
  P1{"Ok(Outcome::Help)<br/>crates/plugins/terminal/src/position_input.rs:311"}
  B78["B78 Help) arm"]
  E0 --> P1
  P1 -- "yes" --> B78
  P2{"Ok(Outcome::Parsed(parsed))<br/>crates/plugins/terminal/src/position_input.rs:312"}
  B79["B79 Parsed arm"]
  E0 --> P2
  P2 -- "yes" --> B79
  P3{"Err(message)<br/>crates/plugins/terminal/src/position_input.rs:313"}
  B80["B80 Err arm"]
  E0 --> P3
  P3 -- "yes" --> B80
```

```mermaid
flowchart TD
  E0(["terminal::parse_inner"])
  P1{"argv.first().is_some_and(&#124;arg&#124; arg == &quot;help&quot;) &#124;&#124; argv.iter().any(&#124;arg&#124; arg == &quot;--help&quot; &#124;&#124; arg == &quot;-h&quot;)<br/>crates/plugins/terminal/src/position_input.rs:323"}
  B81["B81 argv first guard"]
  E0 --> P1
  P1 -- "yes" --> B81
  P2{"argv.is_empty()<br/>crates/plugins/terminal/src/position_input.rs:328"}
  B82["B82 argv is_empty guard"]
  E0 --> P2
  P2 -- "yes" --> B82
  P3{"index &lt; argv.len()<br/>crates/plugins/terminal/src/position_input.rs:349"}
  B83["B83 index argv"]
  E0 --> P3
  P3 -- "yes" --> B83
  P4{"&quot;--json&quot;<br/>crates/plugins/terminal/src/position_input.rs:352"}
  B84["B84 &quot;--json&quot; arm"]
  E0 --> P4
  P4 -- "yes" --> B84
  P5{"mark(&amp;mut seen, &quot;--json&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:353"}
  B85["B85 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B85
  P6{"&quot;--simulate-only&quot;<br/>crates/plugins/terminal/src/position_input.rs:356"}
  B86["B86 &quot;--simulate-only&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B86
  P7{"mark(&amp;mut seen, &quot;--simulate-only&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:357"}
  B87["B87 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B87
  P8{"&quot;--execute&quot;<br/>crates/plugins/terminal/src/position_input.rs:360"}
  B88["B88 &quot;--execute&quot; arm"]
  E0 --> P8
  P8 -- "yes" --> B88
  P9{"mark(&amp;mut seen, &quot;--execute&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:361"}
  B89["B89 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B89
  P10{"&quot;--yes&quot; &#124; &quot;-y&quot;<br/>crates/plugins/terminal/src/position_input.rs:364"}
  B90["B90 &quot;--yes&quot; arm"]
  E0 --> P10
  P10 -- "yes" --> B90
  P11{"&quot;--all&quot;<br/>crates/plugins/terminal/src/position_input.rs:365"}
  B91["B91 &quot;--all&quot; arm"]
  E0 --> P11
  P11 -- "yes" --> B91
  P12{"mark(&amp;mut seen, &quot;--all&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:366"}
  B92["B92 propagate error"]
  E0 --> P12
  P12 -- "yes" --> B92
  P13{"&quot;--market&quot;<br/>crates/plugins/terminal/src/position_input.rs:369"}
  B93["B93 &quot;--market&quot; arm"]
  E0 --> P13
  P13 -- "yes" --> B93
  P14{"mark(&amp;mut seen, &quot;--market&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:370"}
  B94["B94 propagate error"]
  E0 --> P14
  P14 -- "yes" --> B94
  P15{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:371"}
  B95["B95 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B95
  P16{"&quot;--reserve&quot;<br/>crates/plugins/terminal/src/position_input.rs:373"}
  B96["B96 &quot;--reserve&quot; arm"]
  E0 --> P16
  P16 -- "yes" --> B96
  P17{"mark(&amp;mut seen, &quot;--reserve&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:374"}
  B97["B97 propagate error"]
  E0 --> P17
  P17 -- "yes" --> B97
  P18{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:375"}
  B98["B98 propagate error"]
  E0 --> P18
  P18 -- "yes" --> B98
  P19{"&quot;--obligation&quot;<br/>crates/plugins/terminal/src/position_input.rs:377"}
  B99["B99 &quot;--obligation&quot; arm"]
  E0 --> P19
  P19 -- "yes" --> B99
  P20{"mark(&amp;mut seen, &quot;--obligation&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:378"}
  B100["B100 propagate error"]
  E0 --> P20
  P20 -- "yes" --> B100
  P21{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:379"}
  B101["B101 propagate error"]
  E0 --> P21
  P21 -- "yes" --> B101
  P22{"&quot;--wallet&quot;<br/>crates/plugins/terminal/src/position_input.rs:381"}
  B102["B102 &quot;--wallet&quot; arm"]
  E0 --> P22
  P22 -- "yes" --> B102
  P23{"mark(&amp;mut seen, &quot;--wallet&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:382"}
  B103["B103 propagate error"]
  E0 --> P23
  P23 -- "yes" --> B103
  P24{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:383"}
  B104["B104 propagate error"]
  E0 --> P24
  P24 -- "yes" --> B104
  P25{"&quot;--liquidity-base-units&quot;<br/>crates/plugins/terminal/src/position_input.rs:385"}
  B105["B105 &quot;--liquidity-base-units&quot; arm"]
  E0 --> P25
  P25 -- "yes" --> B105
  P26{"mark(&amp;mut seen, &quot;--liquidity-base-units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:386"}
  B106["B106 propagate error"]
  E0 --> P26
  P26 -- "yes" --> B106
  P27{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:387"}
  B107["B107 propagate error"]
  E0 --> P27
  P27 -- "yes" --> B107
  P28{"&quot;--collateral-base-units&quot;<br/>crates/plugins/terminal/src/position_input.rs:389"}
  B108["B108 &quot;--collateral-base-units&quot; arm"]
  E0 --> P28
  P28 -- "yes" --> B108
  P29{"mark(&amp;mut seen, &quot;--collateral-base-units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:390"}
  B109["B109 propagate error"]
  E0 --> P29
  P29 -- "yes" --> B109
  P30{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:391"}
  B110["B110 propagate error"]
  E0 --> P30
  P30 -- "yes" --> B110
  P31{"&quot;--confirm-digest&quot;<br/>crates/plugins/terminal/src/position_input.rs:393"}
  B111["B111 &quot;--confirm-digest&quot; arm"]
  E0 --> P31
  P31 -- "yes" --> B111
  P32{"mark(&amp;mut seen, &quot;--confirm-digest&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:394"}
  B112["B112 propagate error"]
  E0 --> P32
  P32 -- "yes" --> B112
  P33{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:395"}
  B113["B113 propagate error"]
  E0 --> P33
  P33 -- "yes" --> B113
  P34{"&quot;--rpc-url&quot;<br/>crates/plugins/terminal/src/position_input.rs:397"}
  B114["B114 &quot;--rpc-url&quot; arm"]
  E0 --> P34
  P34 -- "yes" --> B114
  P35{"mark(&amp;mut seen, &quot;--rpc-url&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:398"}
  B115["B115 propagate error"]
  E0 --> P35
  P35 -- "yes" --> B115
  P36{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:399"}
  B116["B116 propagate error"]
  E0 --> P36
  P36 -- "yes" --> B116
  P37{"&quot;--config&quot;<br/>crates/plugins/terminal/src/position_input.rs:401"}
  B117["B117 &quot;--config&quot; arm"]
  E0 --> P37
  P37 -- "yes" --> B117
  P38{"mark(&amp;mut seen, &quot;--config&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:402"}
  B118["B118 propagate error"]
  E0 --> P38
  P38 -- "yes" --> B118
  P39{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:403"}
  B119["B119 propagate error"]
  E0 --> P39
  P39 -- "yes" --> B119
  P40{"value.is_empty()<br/>crates/plugins/terminal/src/position_input.rs:404"}
  B120["B120 value is_empty guard"]
  E0 --> P40
  P40 -- "yes" --> B120
  P41{"&quot;--network&quot;<br/>crates/plugins/terminal/src/position_input.rs:409"}
  B121["B121 &quot;--network&quot; arm"]
  E0 --> P41
  P41 -- "yes" --> B121
  P42{"mark(&amp;mut seen, &quot;--network&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:410"}
  B122["B122 propagate error"]
  E0 --> P42
  P42 -- "yes" --> B122
  P43{"take_value(argv, &amp;mut index)?<br/>crates/plugins/terminal/src/position_input.rs:411"}
  B123["B123 propagate error"]
  E0 --> P43
  P43 -- "yes" --> B123
  P44{"Network::from_str(&amp;value).map_err(&#124;_&#124; &quot;unsupported network name&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:412"}
  B124["B124 propagate error"]
  E0 --> P44
  P44 -- "yes" --> B124
  P45{"network != Network::MainnetBeta<br/>crates/plugins/terminal/src/position_input.rs:413"}
  B125["B125 network Network guard"]
  E0 --> P45
  P45 -- "yes" --> B125
  P46{"&quot;--version&quot; &#124; &quot;-V&quot; &#124; &quot;version&quot;<br/>crates/plugins/terminal/src/position_input.rs:417"}
  B126["B126 &quot;--version&quot; arm"]
  E0 --> P46
  P46 -- "yes" --> B126
  P47{"_ if arg.starts_with('-')<br/>crates/plugins/terminal/src/position_input.rs:418"}
  B127["B127 pattern arm"]
  E0 --> P47
  P47 -- "yes" --> B127
  P48{"_<br/>crates/plugins/terminal/src/position_input.rs:419"}
  B128["B128 default arm"]
  E0 --> P48
  P48 -- "yes" --> B128
  P49{"command_text.is_some()<br/>crates/plugins/terminal/src/position_input.rs:420"}
  B129["B129 command_text is_some guard"]
  E0 --> P49
  P49 -- "yes" --> B129
  P50{"!matches!( arg, &quot;deposit-collateral&quot; &#124; &quot;withdraw-collateral&quot; &#124; &quot;repay&quot; &#124; &quot;borrow&quot; )<br/>crates/plugins/terminal/src/position_input.rs:423"}
  B130["B130 arg deposit guard"]
  E0 --> P50
  P50 -- "yes" --> B130
  P51{"command_text.ok_or(&quot;missing command&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:437"}
  B131["B131 propagate error"]
  E0 --> P51
  P51 -- "yes" --> B131
  P52{"&quot;deposit-collateral&quot;<br/>crates/plugins/terminal/src/position_input.rs:438"}
  B132["B132 &quot;deposit-collateral&quot; arm"]
  E0 --> P52
  P52 -- "yes" --> B132
  P53{"&quot;withdraw-collateral&quot;<br/>crates/plugins/terminal/src/position_input.rs:439"}
  B133["B133 &quot;withdraw-collateral&quot; arm"]
  E0 --> P53
  P53 -- "yes" --> B133
  P54{"&quot;repay&quot;<br/>crates/plugins/terminal/src/position_input.rs:440"}
  B134["B134 &quot;repay&quot; arm"]
  E0 --> P54
  P54 -- "yes" --> B134
  P55{"&quot;borrow&quot;<br/>crates/plugins/terminal/src/position_input.rs:441"}
  B135["B135 &quot;borrow&quot; arm"]
  E0 --> P55
  P55 -- "yes" --> B135
  P56{"_<br/>crates/plugins/terminal/src/position_input.rs:442"}
  B136["B136 default arm"]
  E0 --> P56
  P56 -- "yes" --> B136
  P57{"Command::DepositCollateral<br/>crates/plugins/terminal/src/position_input.rs:446"}
  B137["B137 DepositCollateral arm"]
  E0 --> P57
  P57 -- "yes" --> B137
  P58{"collateral.is_some() &#124;&#124; all_collateral<br/>crates/plugins/terminal/src/position_input.rs:447"}
  B138["B138 collateral is_some guard"]
  E0 --> P58
  P58 -- "yes" --> B138
  P59{"liquidity .as_deref() .ok_or(&quot;deposit-collateral requires --liquidity-base-units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:450"}
  B139["B139 propagate error"]
  E0 --> P59
  P59 -- "yes" --> B139
  P60{"LiquidityN::parse_decimal(text).map_err(&#124;_&#124; &quot;invalid liquidity base units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:454"}
  B140["B140 propagate error"]
  E0 --> P60
  P60 -- "yes" --> B140
  P61{"Command::WithdrawCollateral<br/>crates/plugins/terminal/src/position_input.rs:457"}
  B141["B141 WithdrawCollateral arm"]
  E0 --> P61
  P61 -- "yes" --> B141
  P62{"liquidity.is_some()<br/>crates/plugins/terminal/src/position_input.rs:458"}
  B142["B142 liquidity is_some guard"]
  E0 --> P62
  P62 -- "yes" --> B142
  P63{"(Some(_), true)<br/>crates/plugins/terminal/src/position_input.rs:462"}
  B143["B143 pattern arm"]
  E0 --> P63
  P63 -- "yes" --> B143
  P64{"(Some(text), false)<br/>crates/plugins/terminal/src/position_input.rs:463"}
  B144["B144 pattern arm"]
  E0 --> P64
  P64 -- "yes" --> B144
  P65{"CollateralN::parse_decimal(text) .map_err(&#124;_&#124; &quot;invalid collateral base units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:464"}
  B145["B145 propagate error"]
  E0 --> P65
  P65 -- "yes" --> B145
  P66{"(None, true)<br/>crates/plugins/terminal/src/position_input.rs:468"}
  B146["B146 pattern arm"]
  E0 --> P66
  P66 -- "yes" --> B146
  P67{"(None, false)<br/>crates/plugins/terminal/src/position_input.rs:469"}
  B147["B147 pattern arm"]
  E0 --> P67
  P67 -- "yes" --> B147
  P68{"Command::Repay<br/>crates/plugins/terminal/src/position_input.rs:474"}
  B148["B148 Repay arm"]
  E0 --> P68
  P68 -- "yes" --> B148
  P69{"collateral.is_some() &#124;&#124; all_collateral<br/>crates/plugins/terminal/src/position_input.rs:475"}
  B149["B149 collateral is_some guard"]
  E0 --> P69
  P69 -- "yes" --> B149
  P70{"liquidity .as_deref() .ok_or(&quot;repay requires --liquidity-base-units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:478"}
  B150["B150 propagate error"]
  E0 --> P70
  P70 -- "yes" --> B150
  P71{"LiquidityCap::parse_decimal(text).map_err(&#124;_&#124; &quot;invalid liquidity base units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:482"}
  B151["B151 propagate error"]
  E0 --> P71
  P71 -- "yes" --> B151
  P72{"Command::Borrow<br/>crates/plugins/terminal/src/position_input.rs:485"}
  B152["B152 Borrow arm"]
  E0 --> P72
  P72 -- "yes" --> B152
  P73{"collateral.is_some() &#124;&#124; all_collateral<br/>crates/plugins/terminal/src/position_input.rs:486"}
  B153["B153 collateral is_some guard"]
  E0 --> P73
  P73 -- "yes" --> B153
  P74{"liquidity .as_deref() .ok_or(&quot;borrow requires --liquidity-base-units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:489"}
  B154["B154 propagate error"]
  E0 --> P74
  P74 -- "yes" --> B154
  P75{"NetLiquidityN::parse_decimal(text).map_err(&#124;_&#124; &quot;invalid liquidity base units&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:493"}
  B155["B155 propagate error"]
  E0 --> P75
  P75 -- "yes" --> B155
  P76{"Some(text)<br/>crates/plugins/terminal/src/position_input.rs:499"}
  B156["B156 Some arm"]
  E0 --> P76
  P76 -- "yes" --> B156
  P77{"ConfirmationDigest::parse_hex(text).map_err(&#124;_&#124; &quot;invalid confirmation digest&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:500"}
  B157["B157 propagate error"]
  E0 --> P77
  P77 -- "yes" --> B157
  P78{"None<br/>crates/plugins/terminal/src/position_input.rs:502"}
  B158["B158 None arm"]
  E0 --> P78
  P78 -- "yes" --> B158
  P79{"(true, true, _)<br/>crates/plugins/terminal/src/position_input.rs:505"}
  B159["B159 pattern arm"]
  E0 --> P79
  P79 -- "yes" --> B159
  P80{"(true, false, Some(_))<br/>crates/plugins/terminal/src/position_input.rs:506"}
  B160["B160 pattern arm"]
  E0 --> P80
  P80 -- "yes" --> B160
  P81{"(false, true, None)<br/>crates/plugins/terminal/src/position_input.rs:507"}
  B161["B161 pattern arm"]
  E0 --> P81
  P81 -- "yes" --> B161
  P82{"(false, false, Some(_))<br/>crates/plugins/terminal/src/position_input.rs:508"}
  B162["B162 pattern arm"]
  E0 --> P82
  P82 -- "yes" --> B162
  P83{"(false, true, Some(digest))<br/>crates/plugins/terminal/src/position_input.rs:509"}
  B163["B163 pattern arm"]
  E0 --> P83
  P83 -- "yes" --> B163
  P84{"(false, false, None) &#124; (true, false, None)<br/>crates/plugins/terminal/src/position_input.rs:510"}
  B164["B164 pattern arm"]
  E0 --> P84
  P84 -- "yes" --> B164
  P85{"parse_account(market, &quot;missing --market&quot;, &quot;invalid market account&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:513"}
  B165["B165 propagate error"]
  E0 --> P85
  P85 -- "yes" --> B165
  P86{"parse_account(reserve, &quot;missing --reserve&quot;, &quot;invalid reserve account&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:514"}
  B166["B166 propagate error"]
  E0 --> P86
  P86 -- "yes" --> B166
  P87{"Some(text)<br/>crates/plugins/terminal/src/position_input.rs:516"}
  B167["B167 Some arm"]
  E0 --> P87
  P87 -- "yes" --> B167
  P88{"WalletAddress::parse(&amp;text).map_err(&#124;_&#124; &quot;invalid obligation account&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:517"}
  B168["B168 propagate error"]
  E0 --> P88
  P88 -- "yes" --> B168
  P89{"None<br/>crates/plugins/terminal/src/position_input.rs:520"}
  B169["B169 None arm"]
  E0 --> P89
  P89 -- "yes" --> B169
  P90{"parse_wallet(wallet)?<br/>crates/plugins/terminal/src/position_input.rs:522"}
  B170["B170 propagate error"]
  E0 --> P90
  P90 -- "yes" --> B170
  P91{"PositionRequest::new(scope, wallet, market, obligation, reserve, action, mode) .map_err(&#124;_&#124; &quot;invalid position request&quot;)?<br/>crates/plugins/terminal/src/position_input.rs:527"}
  B171["B171 propagate error"]
  E0 --> P91
  P91 -- "yes" --> B171
  P92{"resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)?<br/>crates/plugins/terminal/src/position_input.rs:529"}
  B172["B172 propagate error"]
  E0 --> P92
  P92 -- "yes" --> B172
  P93{"json<br/>crates/plugins/terminal/src/position_input.rs:533"}
  B173["B173 json guard"]
  E0 --> P93
  P93 -- "yes" --> B173
  P94{"!(json)<br/>crates/plugins/terminal/src/position_input.rs:535"}
  B174["B174 fallback branch"]
  E0 --> P94
  P94 -- "yes" --> B174
```

```mermaid
flowchart TD
  E0(["terminal::run"])
  P1{"OutputMode::Text<br/>crates/plugins/terminal/src/position_output.rs:40"}
  B175["B175 Text arm"]
  E0 --> P1
  P1 -- "yes" --> B175
  P2{"OutputMode::Json<br/>crates/plugins/terminal/src/position_output.rs:44"}
  B176["B176 Json arm"]
  E0 --> P2
  P2 -- "yes" --> B176
  P3{"contains_sensitive_material(&amp;content)<br/>crates/plugins/terminal/src/position_output.rs:50"}
  B177["B177 contains_sensitive_material content gua…"]
  E0 --> P3
  P3 -- "yes" --> B177
```

```mermaid
flowchart TD
  E0(["terminal::position_report_exit_code"])
  P1{"PositionStatus::Simulated &#124; PositionStatus::Confirmed<br/>crates/plugins/terminal/src/position_output.rs:65"}
  B178["B178 Confirmed arm"]
  E0 --> P1
  P1 -- "yes" --> B178
  P2{"PositionStatus::Refused &#124; PositionStatus::SimulationFailed &#124; PositionStatus::NeedsPreview &#124; PositionStatus::Failed &#124; PositionStatus::Rejected &#124; PositionStatus::Unknown<br/>crates/plugins/terminal/src/position_output.rs:66"}
  B179["B179 Unknown arm"]
  E0 --> P2
  P2 -- "yes" --> B179
```

```mermaid
flowchart TD
  E0(["terminal::render_position_text"])
  P1{"report.accounts().is_empty()<br/>crates/plugins/terminal/src/position_output.rs:668"}
  B223["B223 report accounts guard"]
  E0 --> P1
  P1 -- "yes" --> B223
  P2{"!(report.accounts().is_empty())<br/>crates/plugins/terminal/src/position_output.rs:673"}
  B224["B224 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B224
  P3{"report.rent().is_empty()<br/>crates/plugins/terminal/src/position_output.rs:694"}
  B225["B225 report rent guard"]
  E0 --> P3
  P3 -- "yes" --> B225
  P4{"Some(reason)<br/>crates/plugins/terminal/src/position_output.rs:696"}
  B226["B226 Some arm"]
  E0 --> P4
  P4 -- "yes" --> B226
  P5{"None<br/>crates/plugins/terminal/src/position_output.rs:697"}
  B227["B227 None arm"]
  E0 --> P5
  P5 -- "yes" --> B227
  P6{"!(report.rent().is_empty())<br/>crates/plugins/terminal/src/position_output.rs:699"}
  B228["B228 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B228
  P7{"report.warnings().is_empty()<br/>crates/plugins/terminal/src/position_output.rs:726"}
  B229["B229 report warnings guard"]
  E0 --> P7
  P7 -- "yes" --> B229
  P8{"!(report.warnings().is_empty())<br/>crates/plugins/terminal/src/position_output.rs:728"}
  B230["B230 fallback branch"]
  E0 --> P8
  P8 -- "yes" --> B230
  P9{"report.missing_reasons().is_empty()<br/>crates/plugins/terminal/src/position_output.rs:766"}
  B231["B231 report missing_reasons guard"]
  E0 --> P9
  P9 -- "yes" --> B231
  P10{"!(report.missing_reasons().is_empty())<br/>crates/plugins/terminal/src/position_output.rs:768"}
  B232["B232 fallback branch"]
  E0 --> P10
  P10 -- "yes" --> B232
```

```mermaid
flowchart TD
  E0(["terminal::render_report_text"])
  P1{"Some(key)<br/>crates/plugins/terminal/src/render/write.rs:579"}
  B527["B527 Some arm"]
  E0 --> P1
  P1 -- "yes" --> B527
  P2{"None<br/>crates/plugins/terminal/src/render/write.rs:580"}
  B528["B528 None arm"]
  E0 --> P2
  P2 -- "yes" --> B528
  P3{"Some(id)<br/>crates/plugins/terminal/src/render/write.rs:587"}
  B529["B529 Some arm"]
  E0 --> P3
  P3 -- "yes" --> B529
  P4{"None<br/>crates/plugins/terminal/src/render/write.rs:588"}
  B530["B530 None arm"]
  E0 --> P4
  P4 -- "yes" --> B530
  P5{"AmountSpec::LiquidityBaseUnits(value)<br/>crates/plugins/terminal/src/render/write.rs:605"}
  B531["B531 LiquidityBaseUnits arm"]
  E0 --> P5
  P5 -- "yes" --> B531
  P6{"AmountSpec::CollateralBaseUnits(value)<br/>crates/plugins/terminal/src/render/write.rs:612"}
  B532["B532 CollateralBaseUnits arm"]
  E0 --> P6
  P6 -- "yes" --> B532
  P7{"AmountSpec::AllCollateral<br/>crates/plugins/terminal/src/render/write.rs:619"}
  B533["B533 AllCollateral arm"]
  E0 --> P7
  P7 -- "yes" --> B533
  P8{"let Some(quote) = report.quote()<br/>crates/plugins/terminal/src/render/write.rs:621"}
  B534["B534 quote report guard"]
  E0 --> P8
  P8 -- "yes" --> B534
  P9{"CollateralQuote::Deposit &#123; requested_liquidity, actual_liquidity, minted_collateral, liquidity_decimals, collateral_decimals, bounds, &#125;<br/>crates/plugins/terminal/src/render/write.rs:623"}
  B535["B535 Deposit arm"]
  E0 --> P9
  P9 -- "yes" --> B535
  P10{"CollateralQuote::Withdraw &#123; collateral, expected_liquidity, liquidity_decimals, collateral_decimals, bounds, projected_ltv, projected_health, closes_obligation, &#125;<br/>crates/plugins/terminal/src/render/write.rs:641"}
  B536["B536 Withdraw arm"]
  E0 --> P10
  P10 -- "yes" --> B536
  P11{"!(let Some(quote) = report.quote())<br/>crates/plugins/terminal/src/render/write.rs:669"}
  B537["B537 fallback branch"]
  E0 --> P11
  P11 -- "yes" --> B537
  P12{"WriteObligationAction::Existing &#123; address &#125;<br/>crates/plugins/terminal/src/render/write.rs:673"}
  B538["B538 Existing arm"]
  E0 --> P12
  P12 -- "yes" --> B538
  P13{"WriteObligationAction::Created &#123; pda, tag, id, created_user_metadata, rent_lamports, &#125;<br/>crates/plugins/terminal/src/render/write.rs:677"}
  B539["B539 Created arm"]
  E0 --> P13
  P13 -- "yes" --> B539
  P14{"Some(id)<br/>crates/plugins/terminal/src/render/write.rs:694"}
  B540["B540 Some arm"]
  E0 --> P14
  P14 -- "yes" --> B540
  P15{"None<br/>crates/plugins/terminal/src/render/write.rs:695"}
  B541["B541 None arm"]
  E0 --> P15
  P15 -- "yes" --> B541
  P16{"report.rent().is_empty()<br/>crates/plugins/terminal/src/render/write.rs:702"}
  B542["B542 report rent guard"]
  E0 --> P16
  P16 -- "yes" --> B542
  P17{"!(report.rent().is_empty())<br/>crates/plugins/terminal/src/render/write.rs:704"}
  B543["B543 fallback branch"]
  E0 --> P17
  P17 -- "yes" --> B543
  P18{"Some(fee)<br/>crates/plugins/terminal/src/render/write.rs:725"}
  B544["B544 Some arm"]
  E0 --> P18
  P18 -- "yes" --> B544
  P19{"None<br/>crates/plugins/terminal/src/render/write.rs:726"}
  B545["B545 None arm"]
  E0 --> P19
  P19 -- "yes" --> B545
  P20{"Some(digest)<br/>crates/plugins/terminal/src/render/write.rs:732"}
  B546["B546 Some arm"]
  E0 --> P20
  P20 -- "yes" --> B546
  P21{"None<br/>crates/plugins/terminal/src/render/write.rs:733"}
  B547["B547 None arm"]
  E0 --> P21
  P21 -- "yes" --> B547
  P22{"Some(signature)<br/>crates/plugins/terminal/src/render/write.rs:744"}
  B548["B548 Some arm"]
  E0 --> P22
  P22 -- "yes" --> B548
  P23{"None<br/>crates/plugins/terminal/src/render/write.rs:745"}
  B549["B549 None arm"]
  E0 --> P23
  P23 -- "yes" --> B549
  P24{"Some(slot)<br/>crates/plugins/terminal/src/render/write.rs:751"}
  B550["B550 Some arm"]
  E0 --> P24
  P24 -- "yes" --> B550
  P25{"None<br/>crates/plugins/terminal/src/render/write.rs:752"}
  B551["B551 None arm"]
  E0 --> P25
  P25 -- "yes" --> B551
  P26{"Some(time)<br/>crates/plugins/terminal/src/render/write.rs:758"}
  B552["B552 Some arm"]
  E0 --> P26
  P26 -- "yes" --> B552
  P27{"None<br/>crates/plugins/terminal/src/render/write.rs:759"}
  B553["B553 None arm"]
  E0 --> P27
  P27 -- "yes" --> B553
  P28{"Some(time)<br/>crates/plugins/terminal/src/render/write.rs:765"}
  B554["B554 Some arm"]
  E0 --> P28
  P28 -- "yes" --> B554
  P29{"None<br/>crates/plugins/terminal/src/render/write.rs:766"}
  B555["B555 None arm"]
  E0 --> P29
  P29 -- "yes" --> B555
  P30{"report.issues().is_empty()<br/>crates/plugins/terminal/src/render/write.rs:773"}
  B556["B556 report issues guard"]
  E0 --> P30
  P30 -- "yes" --> B556
  P31{"!(report.issues().is_empty())<br/>crates/plugins/terminal/src/render/write.rs:775"}
  B557["B557 fallback branch"]
  E0 --> P31
  P31 -- "yes" --> B557
  P32{"Some(action)<br/>crates/plugins/terminal/src/render/write.rs:792"}
  B558["B558 Some arm"]
  E0 --> P32
  P32 -- "yes" --> B558
  P33{"None<br/>crates/plugins/terminal/src/render/write.rs:793"}
  B559["B559 None arm"]
  E0 --> P33
  P33 -- "yes" --> B559
  P34{"Some(code)<br/>crates/plugins/terminal/src/render/write.rs:799"}
  B560["B560 Some arm"]
  E0 --> P34
  P34 -- "yes" --> B560
  P35{"None<br/>crates/plugins/terminal/src/render/write.rs:800"}
  B561["B561 None arm"]
  E0 --> P35
  P35 -- "yes" --> B561
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B385, B386, B387, B388, B389, B390, B391, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B410, B411, B412, B413, B414, B415, B416, B417, B418, B419, B420, B421, B422, B423, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433, B434, B435, B436, B437, B438, B439, B440, B441, B442, B443, B444, B445, B446, B447, B448, B449, B450, B451, B452, B453, B454, B455, B456, B457, B458, B459, B460, B461, B462, B463, B464, B465, B466, B467, B468, B469, B470, B471, B472, B473, B474, B475, B476, B477, B478, B479, B480, B481, B482, B483, B484, B485, B486, B487, B488, B489, B490, B491, B492, B493, B494, B495, B496, B497, B498, B499, B500, B501, B502, B503, B504, B505, B506, B507, B508, B509, B510, B511, B512, B513, B514, B515, B516, B517, B518, B519, B520, B521, B522, B523, B524, B525, B526 -->

<!-- branch-map: {"version":1,"mode":"9499687a98481f6a9e752566","ignored":["00124615d53aab828bbc69ce","008770ee5d45c43311f57d68","00ecd29f352525be3184377f","027fc8e8e92dc498a508072a","0344044758d0ca44315dd487","03d33e04136cc4f085bda912","044211a681732c1d02a95e1d","046f0fccddffb1618ccb8d51","04e5594d7443c951510c0b8c","04e6b3adedd468343937dcd2","0521523ff3ffa3c28d1a2850","066bbab01e6fc50d87154323","0765ae96d1f3fc93feae401c","077d74842d525c09080e3f3e","07fdd2c338d2d2ad6246034d","083abc5444fa7936669b7b17","0864a2350354afdcc9544a62","09085b17f56bd391646dd681","0948fa49dd47d4304ee898e2","095a5b374a3d788566f18c97","09a5fdfaba4f2eabe3ac36b9","09d9dc11266b67af5036d2c5","0a35bc9f5a0a29db4a38d959","0ac4742f639135cebe304361","0ad0fd21b3a88ba52afe7849","0ae602f8d3ff0b7301bcd941","0be08eb170bb1f04357cbc12","0c7067f04a6f6b8da7bb0bab","0c8271100122dc365b1d3de7","0cd48d686f2c024b2c661b18","0e6f9d73ad752de5349f7948","0ebc98125f784153d5b24d97","0ff8105e8fe2f11cac5b5c34","100b4795f31ed37be440e6f0","1071856c3614511c83885ca0","11f5c7f8eebd69bed2475bdd","1283ec9821632be21e7c3951","12c218396f1d7024ad527486","132150e555f609b5317fde5c","13e7df54514710f0e51b211b","144c40a1020996440f7e765b","15c9c4b4f02d272fdae24741","1665ee9a30dd24736cb133dd","16d15b90c8e8c0fbce6b95aa","18aa42144a5da1de4fdbd0da","18f5122214e170849595492d","1995fbd8f9358db2269c40f4","19fccf3c66b8eb6278c62591","1a10db59efa1a57336bafe75","1c8594b5ee38b8c17245db7d","1d4b3a910d353bb8788a730b","1db1e2a7f1b4d79c037611e4","1e9fc685f598a400ff819e18","1ef625f6933a0c6a8fb5548c","1f581aaa6bb2db8f37913d46","22226790c02aff3dcca2aa11","22d14077852f351e01ed5718","23769f5c2e88baaa3c676dc0","239a0a4895e217629427539a","24c3821d9dc603d60b752523","2503b8dcd419865d38f938ad","2636d6e26a949c10e5bb3ef1","264e5ad6fa674bf2f74579e0","277f70cc288a2625736f13c1","27d01a51e756bd421823abd0","28460983874ef3d6ab62a7ca","29386a50c85c907de4c78129","2968fd2245884d62c7a88134","299495795833f8afae88cc8b","2a9856e89ac00a889b930aa8","2abc411d788763812deed6c2","2abedf4521b908c9781862b2","2b966d927372c74a157c8d00","2ba1c5792d2a1d05d0b886c8","2beee969f4a67e73dbe64f91","2cdbd8536291ebaa3788baec","2deaf6f8eaf188ccd5b62e30","2dffa6ad640a7fe52b10691d","2e52ee263220453b28512c12","2ef55ab68d74a6b074b6b1d3","2fa2ec865086b352095e701d","33ef85f19b27163162858ff2","35aa6fb6184fe8c43441d573","367da25cb91ee03c19f2eef3","378dce3e6ad3c1dcf7eb56a9","37a76014043ab7265ae16c5d","38a114ec28b12e2d2851ca59","39d0f2f31e444a67773fca52","3aee72dc569aca9e11618d06","3bed3bb3ed9be2c05b77422a","3c6a458cffa2baefc354b301","3e0ca21e1038ca3695fd7f43","3e5c05a983dfcaaaf4dca522","42059c85600a1328d218411c","4387d18d7376b5dc878ce585","43afe8603e5501ef89093fe5","440d1cdccdc65206968fcd4f","4421b46e62b6279610580de9","4446ae215a5b94f35a354a97","44f3078ffdc58e44e04895de","45617f707b34b495c9073be1","45f5aa606c982ec7af045aca","468f121222cc78260eca475f","4698e1726153e7a78c198df8","48f0afc73ce9ce9d4b0531e4","492c0b010bdb4fb301e30dd4","4947b45f6c7096a8ea5eb05e","49e9316967c03a8f7d44d50e","4b044a57e49b7394888bcd89","4b35b0000afe0623e8f9ba73","4bc9b719de4619f74ab4cca1","4ddac4f37f8d98a913a43375","4e71775ad03d3d27b6f525bf","4f9239d54943e1f3ab8ea94d","5054589f85056991fa7c93e5","5099a85167658b7ddbf06e29","50c6c6ec47c3e1e504cc07d5","50e26d1341251ce1fbfb9720","511d15cda007959528b4992a","513370dbf2eb7351d9516a66","51f11b8cf1e4227aa6251e95","5236bbd8faa2aa89bcbf8457","5291b0adcedb1f1a88180d5a","52bdc698e5268dfb74aedacc","5312e989e99e4232a2d30045","56318689d8a106dacb278722","571d07513cb420fb37cd794b","57683f74c87aef703841433e","57edbb0c08ce0724acb7382b","57f0802d4ca70e78023f2a4b","5849342f30b4c3b31a425c04","588df92e7247d9a98179e091","59139cb87323c6993da2f59c","5926ab6b9f65d361b827924d","593e96496a3396cd2eff8438","597259cd3f3d1a4eb5f21806","597aad2d554c9349a8145c07","59db012aefc3b80344a59340","5a9910efffc0d57afec6bdea","5ae2034b994dffc0e9588ce2","5be4352385bb52b977d358b7","5c3e5f3f393cd649840d643a","5c9b9e700db1e45e47101dc2","5cccd557ceb96bbd0bcdf94a","5f3f68f9d7c5736c08179236","5fcba11d6dac57e7c05a3c91","6000b8290a958b5b9430e5fe","607dacc9204f1c38f1f1da9d","60a6c001f829704cd8cfd496","60ed7a413f210547bae27589","60f4e46fd719a9cd5fa25cc3","60fad70d24bd4de2ad9c7c3f","6170322fce14a77defa644bf","623c89d4247abffb9540f0da","62ac69826c89cb3b366bd403","632d1f0de10e0b5260ffdf99","6346ae91dd8f069e77c926c7","6349da00cd7f9eb9ad711f6b","6354f4d12b462dc7eaa361bd","63c3bfe0da52d142ec0284b4","652808eceac27247b6e38322","657839763128a4c2043ff98d","66aca1b39bd54fd2932c9695","66d7e0381f1db84870afc178","6745bcb6a88750e730729e4f","67deb4ce30124de5d46fc4ed","67e641d303ed30e010b93a33","68627c8968d59ee3e28a9997","686afb67c4f4515aeb49e387","68b99e75dbd7d0fea4898952","68cd6a83d08931fbf059b52a","6a2be31b239db334ae2618c1","6a8460b0b84859db86b11ca4","6b1038f8a27bd596ab42a132","6b480d88663252f15f042535","6bf5023d400fad10994d6616","6bfbd60ace3cebd200a35871","6c8a907bad29b62487821f5e","6cfd106cf08b23e2bdd8e10a","6d038e9aa9399e796ec51a97","6d2e0361a1c878a62fc6dd61","6d86ee4956d67cd63848b0ce","6dea62b1009759e8c176ac8a","6ef67c8525641e1a94eabdb3","6f4e1ffea8d297d42df8e3d1","6f693f2260afe16fe2a0f0ed","6f9254048ab50d0f3e7d58f7","6fae804851fc99ee4602601e","700167518d608dbe18f6d984","70e62c2ac13ec5211452ca8a","72920d6adaa60d1d5e70f961","73319b1fb000ae19c12c244a","735e599cd90708826891b545","740fb5721c00ae63fb294a73","7529c7f47798fb1338faa402","75692cf94ff702a568fb753e","757505eae71a2c73e80e2b60","75fdf6e70a898ebecffb141b","761ec3ab002dcb636b3eade9","77d48a99da5ef534375f6423","77e455d63032cc2c31fd6ea8","7809e61a057f3a0c227a65c6","786a284dcb20127dc0b396ed","78a66266cfff6ccd447fbba8","78ac2367b4adcaae061bb20e","78ebfe3d7675bf8dfb6a0cc6","7919718a96355094a889bb67","79bd4edd396c3b57923cff16","7a70c40089a6b87af84b7359","7ab5ab20de0422f1444b52ef","7b7a9e6e5d65ac759056b440","7bad2619a633e71fa2da2fa1","7be9a9e9e014ba50350c6cb5","7c54d0836f8a311ac559e3e7","7c60eb29595210ec756a0381","7d095dbe35c29bfbdca64d45","7e112feec491195120e79be1","7e81d5cfeaf6ce4fb3921bfb","7ea36b14db422ccb86407960","7f7b8ffc57ba225a2c7fb48c","7fab3993c33acd8e3fdaed82","8026ee05cb428fbbddc6e8f0","8154a72a7a4b7bfdc4df8051","8275f3c52041928903e13be0","834bd20176a2452679aa586c","85e466eef8e3bfd79add72d1","860606fde91227383e5bc485","86f0ab159e86aa001e7f3883","86fc7e8ef756dff7e2b4cfa1","8970f771a99d26740f77df0a","8ac45a0309bbdd6bfd0cb4fc","8cd2b7e8bad2285ff09f0e9b","8d38d18e0c008f4dd43b27f9","8dc01ee8fc12f6338be0cf4b","8de6d90eecae73a8143d34e8","8e7ff8c160aa92f78f3ded81","8ec7e368185d3c04cc7b992d","900980a2f940569928ffe161","9011fd0dd959d7acc967724a","90e0300d7672a9e57938d3a7","912eeecd52e065f9292d2e6d","92013b9feaef775dd12427ac","9271764919cf3886da39c376","92b9c63220d8d1840675985b","937b6446b793fbc8a19fa471","957b33c67bb29a9b7e6cf563","96eab9296932034b5c0d947a","99824ea30624e86172699c5e","99ba6f217aa81b4239613a5f","9a80d43578c5791847226697","9a940c0bda0e428fc2247937","9bb94a4ceeccd5b9910f8862","9bedd88ae7fbc58e152055fc","9c2af4b2fe94d1d998d00bae","9c82aecb57ce1c728f208b49","9d7dc063c8ab427b0ad65522","9e19cdc425aa4968c49cac19","9eb46094d6a463406f852482","9f548e041d8594136de8783a","9f89f12ae5748677ae4519d0","a0b43d90ab136e726fe6f307","a14fbfa9532dd038d2695aac","a2630b3af8cfc23f1c5554d9","a551fc0ae447526240c5ad0b","a565a8f666da170064a9ab35","a5c0faed72fb85ed0f41d950","a5ccb0e4e991afc0d9d48e67","a6ebd2317926472a2ff9128d","a70152791e12ba5388eb8726","a84d1d140fd444f18dba0ffa","a976256527c2eba3a6b7f186","a9ae10450a5a70e1e05a6b63","aa1abac1a95312203cad2bfe","aa6788b7296e77dcdeefa0ce","aaf6206503f2f7194e18e8c8","ac4b7401e305c1280995b519","ac55747ffaeeb780d402df40","aff2d3880c490577e4130125","b156e4407a541ed6508cac37","b1709456b6ac97c6fa307ced","b4d6bd09e7f436de4c05425f","b4e5ad0edec6a0cc3bd52290","b5de048daba57e842068d31f","b62d3b3b9001af735e7e44f8","b64559e85cc1caaa1c9cc2a6","b68b9f3beac6c36fba33638f","b695142b2bea14c2fffa6294","b79ce500d4bad6008b3e5512","b80ab630e93474c141f49cbb","b86e8b6294168ba8145f64a4","b973381cc15f60213922eedc","b99043599ca4dd4cc19aafd1","b9b29d5bf93d07184ebda65a","ba44e25dd622e193bcbf2f81","ba7ad965c20ed5482adfc9c9","ba9b7680cc3e02dad7d69f2c","bb5ba2d03b5c7e6ad712e90a","bb5caf6ca40917f5d1c56055","bc29137e961f1efc630aca22","bc596e79f2ca4159df9f1b12","bc70b1e371571a785e1429da","bc84bec0704e6bc1db92796d","bd68aeda993061c81fa64deb","c04232a817a7bcfe66c042ee","c0735d8b859bd76a2df63893","c1044cc8d9743be86459ccb0","c10c39e39a47a875e841d79f","c15e2b28e63e8b2b7dfa1263","c1a845e32fb406879ae31e89","c1f335a61da4a15981b7ffa0","c2220787d113b101a4975edc","c309916124d652adb04199f4","c32dc0c58e618c05242f6395","c34b796308a4d673e190b618","c4979dc88567894a12ad0987","c4a8c5e7d30f42ef96c564dc","c5a31e18a60ef03a4206613c","c5d2ca9f8079954ff3b6f76d","c6a053ea0d1b47b7a1f6dbb8","c7ea09af5ee658417911a227","c83b01da44018fbfbcf81e2b","c86f9d532fd7a3bbf4b0e442","c9529d8e67a39d4bb5450931","c9aa398e11ee4692cdbaa546","c9e647ac219ec0f2d39f5e60","ca08d59875744bfc38942ca6","ca2fdcbd41da72a5dbf2f6c3","cbb48518fed0ef6e68319957","cc7af0ee4436d1a8e4d98d73","ce4f6454a3a468f225c1cc2d","ce6633ba50f558eea38b6b09","cedd0a02373f8433e6d3d73a","d373ec5e6a6a81b5a5bd526e","d388f3eb65f2a6114153e2b3","d3f23f53c503772e88122163","d434013c3da16635bb2ca1d6","d44d1c172f82b3d0fe71a52e","d49a14aee83f3a7f2b22fe1f","d4b84215a5aa91d877a39d34","d4c2f13d031417e97c388b4f","d4d33d1e4eb367a93a1dd348","d5123f6f015c9f42927ce912","d5174603223b3b3f2cb21f8b","d5b94596730204d6bd56a97c","d5ea96ab6c0ac7c2dee2697c","d701195a7be97c8058ea2eaa","d9940f2a16e6cc438b8b5a95","d999c822e20b7aae8958a35b","da3b9e006390e70b65e6dcf1","da4920e8948573764373caea","db09140e412b59a5c2099b04","db6ebdf8526cfc306d683943","db8205a8a211d87447ea17f6","dba691aa87ba1e72a262535d","dc5ae3e3e09f8ddad6ede1f9","dd8be32c9ad06083a9fb5f83","ddc1305741a57f86b884a686","ddefb8d27b34d80d5b062b82","de2bf5112fb0d6bc4c7de295","df1dea30f9c2770d0452a919","dfe3d2257b1ae73b80bc00f2","e04ff2f6b2a626639bc22696","e08ef4c95f9d75df8dd42b39","e18531f2d32cde2fcaa3658c","e3054406acee3c3f7f7bb854","e31dbd0bf007087b44ac1555","e33e4fefd1ac54fa3158bef3","e3485ae9e0fd1114cd4f7863","e4da8bec0ad82fd70221c78e","e4ef6d2062d66f8cb32a2e50","e56540f29a0cab5ef7cb4df5","e5f76e93f946898fc4c9c8b2","e63ce6868fff6687e2f4540e","e68d542d45a540fe1f8ff270","e72e31df9e23c38cd59ed271","e764e18dd734b740786da6ed","e771f749c356d51cf4bb8df0","e7cc4bb0fd96fa5302370d50","e827f2f56c738e895035e89c","e85a7f7a8b83f57db433f67b","e89c48af621ef1becffa11ad","e8f9f4438d534684bc441126","e94043115b27f91093cc9ea7","e98bc53a627480252067431b","eaf0c8aca182782643157f11","ec9354eb5e0763c4f78a542a","eccceb068754c26c1072be83","eccee8c9fd9e8af1bc71e0b1","ed0efa963fb6bc7d1468a863","ed1ff6bbd2423f6100384fd8","ed88c2b428785955e9da2f58","eda5b6718c529b2d2d7c95f6","ee299a49dd5fa993386ff18e","ef89f717c1849eb0c564725f","f293f2ab7a49e401bfe6d9a3","f2970938cd429b13dc6c64d7","f379dd898761aef63415dbb7","f3943f03d68fc4cc55821985","f4613ed60b8fc5539f053555","f7d860ce0fe3a294c1cc56a7","f7ee761d426efcc4729f575e","f9022db3c5ebed9ac781ceb7","fa676154825f19f4494853bf","face1dff60e2e6f7c9a2b6fb","fae05537d288746d8783c9c2","fbdb185a8c8b6980e6ec2cc0","fc2b7532819e0028a759b3cc","fc3bfe91975833ebdad82dc5","fd2a781773f5f003fc03825e","fd6691bb177d9c36ee99cb5b","fdbf9c0c1fce3c62fa080122","fe06c0af289ae0ce8e96e4e1","fe17bd57bb6fb0ca04d6d546","fe58917f111cdaf2c769d3ac"],"rows":{"B78":["da2af9618f299011c5410ae5","c29dee9cac370fc7035fac21"],"B79":["da2af9618f299011c5410ae5","a110fb21e4d6cf3c08050baa"],"B80":["da2af9618f299011c5410ae5","f14ea3c1e68e876fb2683f16"],"B81":["67bddcaf69051965837d7a5b","88b0d2eec0e3c6fff43282cf"],"B82":["67bddcaf69051965837d7a5b","323a6eed74023146ab3ad551"],"B83":["bbfd323ac1ccd1f862a223ca","61e246ac1ba65e6c99140269"],"B84":["1fb561abcd35b7f8d8ecfacc","492aa4576a4df0ff5090c719"],"B85":["12d67e2f89e82d52cace580a","83fbce5cd2ecf62bc9a0d0b6"],"B86":["1fb561abcd35b7f8d8ecfacc","428a49d7d15dbe9731582741"],"B87":["12d67e2f89e82d52cace580a","f8f8e9a2dea2f1736a5e5524"],"B88":["1fb561abcd35b7f8d8ecfacc","5acb3d139e0c675036aaad0b"],"B89":["12d67e2f89e82d52cace580a","327c4409a5b73a163218c094"],"B90":["1fb561abcd35b7f8d8ecfacc","be663000c3e166b2efcd151f"],"B91":["1fb561abcd35b7f8d8ecfacc","97f0e27c3bb5b4ffebd4a2db"],"B92":["12d67e2f89e82d52cace580a","a9b41f05ae9d38a280858eac"],"B93":["1fb561abcd35b7f8d8ecfacc","1f7455b579b8654163d5b0b3"],"B94":["12d67e2f89e82d52cace580a","dfce821405a4c4d1fda23f5c"],"B95":["12d67e2f89e82d52cace580a","9311829eb67ab49a792eba1f"],"B96":["1fb561abcd35b7f8d8ecfacc","8ce27441b0dd18f3985f5085"],"B97":["12d67e2f89e82d52cace580a","0e31d541aaae1e45f7bab038"],"B98":["12d67e2f89e82d52cace580a","ec464a8ba11802bc5ff2e800"],"B99":["1fb561abcd35b7f8d8ecfacc","06d3bd5e58cb0e8375de4b23"],"B100":["12d67e2f89e82d52cace580a","1ef0e59ea2b006a71292a897"],"B101":["12d67e2f89e82d52cace580a","f5375183f2ecf97aa207d462"],"B102":["1fb561abcd35b7f8d8ecfacc","9e133e98050b6b5d9728e593"],"B103":["12d67e2f89e82d52cace580a","a96c412b8f08833c639d0107"],"B104":["12d67e2f89e82d52cace580a","6c1f7078a26f775d22dfccdc"],"B105":["1fb561abcd35b7f8d8ecfacc","91754ba284032746386b74ba"],"B106":["12d67e2f89e82d52cace580a","36e772c28d6fffc054d8f318"],"B107":["12d67e2f89e82d52cace580a","f94669f261163821d03cbe2d"],"B108":["1fb561abcd35b7f8d8ecfacc","aa389d2067353e61059447ee"],"B109":["12d67e2f89e82d52cace580a","47e2ae9ab36bd9dacb0e3456"],"B110":["12d67e2f89e82d52cace580a","f18b03f628b0b417462c7eb4"],"B111":["1fb561abcd35b7f8d8ecfacc","baa28ed1b7dc331084316084"],"B112":["12d67e2f89e82d52cace580a","2a5d8fcce034d177263860be"],"B113":["12d67e2f89e82d52cace580a","4cd52aa05142773b8f86371f"],"B114":["1fb561abcd35b7f8d8ecfacc","0cee1ea3378bc444a5f95159"],"B115":["12d67e2f89e82d52cace580a","62c2ba72ad6117cae9ed7dea"],"B116":["12d67e2f89e82d52cace580a","8f9f1dd3de53f04bae694eaa"],"B117":["1fb561abcd35b7f8d8ecfacc","22f2906033c44b921c761552"],"B118":["12d67e2f89e82d52cace580a","af2b70a410f9d45634fd27c2"],"B119":["12d67e2f89e82d52cace580a","520bfe4a2e8731ee7b47cfe9"],"B120":["67bddcaf69051965837d7a5b","3ec5666923aac309eed7ac4f"],"B121":["1fb561abcd35b7f8d8ecfacc","c1d697db14a02d749c19165c"],"B122":["12d67e2f89e82d52cace580a","ddc6d4cdba5f16ab71215b6b"],"B123":["12d67e2f89e82d52cace580a","4d4117e66f42a41d5f9a7225"],"B124":["12d67e2f89e82d52cace580a","001228d7d5cc321d51f3cfd7"],"B125":["67bddcaf69051965837d7a5b","780181629036953b713148d4"],"B126":["1fb561abcd35b7f8d8ecfacc","295ea7a2341fa57aff1dc34b"],"B127":["1fb561abcd35b7f8d8ecfacc","3f4b412cfb1137694c6fe0d9"],"B128":["1fb561abcd35b7f8d8ecfacc","a4e4e8025062559d72cda01c"],"B129":["67bddcaf69051965837d7a5b","d7ec6aff57efbdfc9fda9824"],"B130":["67bddcaf69051965837d7a5b","e6f77f8bf772f679c21d568e"],"B131":["12d67e2f89e82d52cace580a","7ba55b4e8be82664c94301b5"],"B132":["1fb561abcd35b7f8d8ecfacc","e30805aa7ec75aeb4ab7e7a1"],"B133":["1fb561abcd35b7f8d8ecfacc","7359ddb7f6cf97f9d8a8fdef"],"B134":["1fb561abcd35b7f8d8ecfacc","d7a08e110b345eeb98713abe"],"B135":["1fb561abcd35b7f8d8ecfacc","e5d918a022fca48068b5253c"],"B136":["1fb561abcd35b7f8d8ecfacc","0fa2a06abb6e28d94200e31d"],"B137":["1fb561abcd35b7f8d8ecfacc","57b63852c2f05f7c14167309"],"B138":["67bddcaf69051965837d7a5b","05c73c47489a350b86098c45"],"B139":["12d67e2f89e82d52cace580a","39131964d018a12e7598e74e"],"B140":["12d67e2f89e82d52cace580a","51805b0c27dfa421c63f6dd9"],"B141":["1fb561abcd35b7f8d8ecfacc","8eaf124913f991e9ff8e68e5"],"B142":["67bddcaf69051965837d7a5b","d245db0ce3dc9a973f4bb191"],"B143":["1fb561abcd35b7f8d8ecfacc","6c7dcb69b98cd72c6632fcc2"],"B144":["1fb561abcd35b7f8d8ecfacc","9d4a2b086107c37b7fe5f0c3"],"B145":["12d67e2f89e82d52cace580a","b1bce268e8e9c623836319ee"],"B146":["1fb561abcd35b7f8d8ecfacc","aa3e051207d5e7b1df9d22bd"],"B147":["1fb561abcd35b7f8d8ecfacc","4fada3457015b43bc0868392"],"B148":["1fb561abcd35b7f8d8ecfacc","eeab64df2d3408ad824bd3be"],"B149":["67bddcaf69051965837d7a5b","da90d331bd50826036fd8665"],"B150":["12d67e2f89e82d52cace580a","b4509bda3bad615621873df5"],"B151":["12d67e2f89e82d52cace580a","9c6fe9bce551185acd73833a"],"B152":["1fb561abcd35b7f8d8ecfacc","317081d0315b62cf4767f581"],"B153":["67bddcaf69051965837d7a5b","516e75c3a542dd92f153d76f"],"B154":["12d67e2f89e82d52cace580a","7662e1e43426e1dedd5fb334"],"B155":["12d67e2f89e82d52cace580a","a9e206082e336067dbb764dc"],"B156":["1fb561abcd35b7f8d8ecfacc","46f601662cc0569b53c1c04a"],"B157":["12d67e2f89e82d52cace580a","8aec1624bed289acb2686076"],"B158":["1fb561abcd35b7f8d8ecfacc","03b0f49104f8858825f59a7c"],"B159":["1fb561abcd35b7f8d8ecfacc","bf29cbdfb1e0e64af0fe1acb"],"B160":["1fb561abcd35b7f8d8ecfacc","de073d72803b183c19e9b455"],"B161":["1fb561abcd35b7f8d8ecfacc","ce9717bf337ad6b41c82ac84"],"B162":["1fb561abcd35b7f8d8ecfacc","663195a25a5f543be1ec266c"],"B163":["1fb561abcd35b7f8d8ecfacc","5854869a06d03d7f2404150a"],"B164":["1fb561abcd35b7f8d8ecfacc","7b11f7094c0e4122f0258a4d"],"B165":["12d67e2f89e82d52cace580a","91c12b649280806dd9db074b"],"B166":["12d67e2f89e82d52cace580a","d40a337be799d0487c60afc1"],"B167":["1fb561abcd35b7f8d8ecfacc","4ecadb96b23aebbb9a423e1b"],"B168":["12d67e2f89e82d52cace580a","815de5aa942e62486329c3f3"],"B169":["1fb561abcd35b7f8d8ecfacc","0a277b52e9153e3bcb82fb1c"],"B170":["12d67e2f89e82d52cace580a","d59a1d0290749a740354d59e"],"B171":["12d67e2f89e82d52cace580a","b08e4984e8d612691755367e"],"B172":["12d67e2f89e82d52cace580a","1f10813dd878a81298bd63f5"],"B173":["67bddcaf69051965837d7a5b","e05906152799b60e17be55bd"],"B174":["445af556de20f9a467e43f05","bc1effde3742434237f56f61"],"B175":["69228fc64e152180c23d8caf","7c3b45f39ac8597ccfc9434d"],"B176":["69228fc64e152180c23d8caf","4085d48948945e5af8523837"],"B177":["e66e892297edf1d97dd7cf2b","cba52377a964a2d62b961126"],"B178":["b170c31e76f4d4fba6033ac7","80a59e208b8c8682be67b7b0"],"B179":["b170c31e76f4d4fba6033ac7","d50869e777a47a1a5ce0bf99"],"B223":["3dd69310bb2d32e481124c0b","8448a049bc216c16548f75cf"],"B224":["c795fe81185bdc81d29724c4","b4317719ff7bee613e41fae4"],"B225":["3dd69310bb2d32e481124c0b","4c89a94b4113f26aaa504122"],"B226":["bc5358de57e73b4176cef18d","e5068d4bb4ccf52ef257cd30"],"B227":["bc5358de57e73b4176cef18d","74af52b843435b858f34a11b"],"B228":["c795fe81185bdc81d29724c4","8ab1d4b96a24f939169333de"],"B229":["3dd69310bb2d32e481124c0b","314b97943b259920344f6543"],"B230":["c795fe81185bdc81d29724c4","b684932105b0a430818edced"],"B231":["3dd69310bb2d32e481124c0b","a7b14e720ad52494a4ebb80b"],"B232":["c795fe81185bdc81d29724c4","f0d322d88c2e890dd09cf862"],"B527":["6b4a1c394089933ff207d217","8ac0421db16ba4f6822e90a5"],"B528":["6b4a1c394089933ff207d217","999dd643d52a7ba1912a28d0"],"B529":["6b4a1c394089933ff207d217","c1376565fdffd5d61be8c479"],"B530":["6b4a1c394089933ff207d217","cd1fe74948bd11d1539d1b9d"],"B531":["6b4a1c394089933ff207d217","3be581c6c03d570f3fe0a5fb"],"B532":["6b4a1c394089933ff207d217","3c9ce732549062741c461a87"],"B533":["6b4a1c394089933ff207d217","ab3872b761a09cf460730bcb"],"B534":["a7c04e451fc32c2d42dba695","97ba3bb6bd7b9ef117c702a4"],"B535":["6b4a1c394089933ff207d217","de1a4f6ec8093a410d743da6"],"B536":["6b4a1c394089933ff207d217","0560ec476ddf591cc3bd4410"],"B537":["704742aa30133919f5294522","8477b0a71a7a9a42b6a5094c"],"B538":["6b4a1c394089933ff207d217","ef1491d8b714bd79d84b529e"],"B539":["6b4a1c394089933ff207d217","9c95ff128d72bd94d339c1b8"],"B540":["6b4a1c394089933ff207d217","4597279e6063322759178148"],"B541":["6b4a1c394089933ff207d217","0b9ecd25510fdadf1a99dd14"],"B542":["a7c04e451fc32c2d42dba695","6281cdf83a3b1f27194717f0"],"B543":["704742aa30133919f5294522","7bcbf2d5cf16dd0ac1463a11"],"B544":["6b4a1c394089933ff207d217","9b42d891fb984c1da6d15261"],"B545":["6b4a1c394089933ff207d217","495ee4ec269ce859fd66f5ad"],"B546":["6b4a1c394089933ff207d217","b80cdafde24232204383246b"],"B547":["6b4a1c394089933ff207d217","5c4d247d4a0920b3da382aef"],"B548":["6b4a1c394089933ff207d217","12e5d04ccb858fea2e05788e"],"B549":["6b4a1c394089933ff207d217","44077e0ff1d27134a567c393"],"B550":["6b4a1c394089933ff207d217","3bfc1364ad9e0554ba85ae21"],"B551":["6b4a1c394089933ff207d217","6d5e996192392c5d82f7e356"],"B552":["6b4a1c394089933ff207d217","98b35a6b5162da3db807505a"],"B553":["6b4a1c394089933ff207d217","3be62d1bdecc783811b1f5b4"],"B554":["6b4a1c394089933ff207d217","0a0703c067437591dfaf9509"],"B555":["6b4a1c394089933ff207d217","8f3c75aad8e81827f6e4d63e"],"B556":["a7c04e451fc32c2d42dba695","beabffeb9d8d4bc71659be88"],"B557":["704742aa30133919f5294522","89fe54a240272f367bebe107"],"B558":["6b4a1c394089933ff207d217","fe450f236c38fa3eb91e0bce"],"B559":["6b4a1c394089933ff207d217","bd91245815eb8a67ebbed447"],"B560":["6b4a1c394089933ff207d217","5341f9c7c79654294c28b438"],"B561":["6b4a1c394089933ff207d217","5a41756c2ccda49a77bc20cf"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
