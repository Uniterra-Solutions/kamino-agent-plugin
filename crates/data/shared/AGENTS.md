# data-shared

`kamino-agent-data` is the cross-boundary pure data layer: it only declares shapes and checked construction, with no judgement methods or policy. It contains `shapes` (identifiers, amounts, exact decimals, slots, evidence, reports), `contracts` (request/result/gap contracts), `positions` (embedded field catalog and version loading), `write` (legacy v1 collateral write intent/preview/report shapes), `position` (frozen v2 position-management request, error codes, plan, receipts, `tx-output/v2` report), `oracle` (Scope price facts and `SimulationOnly` usage ceiling), and `signer` (CLI-visible signer protocol data). Depends only on `kernel`.

## Entries and contracts

- Domain/format validation: each type's `new`, `parse`, `try_from`, `Deserialize`; failures return fixed error codes or `SafeError`.
- v2 reports and errors: `PositionError::code/stage/next_action/command`, `early_refusal`, `with_observed_review`, `with_scan_slot`, `to_amount_spec`.
- This file's tables are scanned from public contracts and error classification branches by the script; many repeated internal enum-string mapping rows have been collapsed by `--prune` with fingerprints kept in branch-map records.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | WalletAddress parse guard | when `WalletAddress::parse(address.as_str()).is_err()` holds; caller receives `Err(invalid("invalid account address"))` | `WalletAddress::parse(address.as_str()).is_err()` | `crates/data/shared/src/oracle.rs:45` | input with `WalletAddress::parse(address.as_str()).is_err()` true | impure ; partial: helper parse |
| `B02` | usize from guard | when `usize::from(value) >= SCOPE_PRICE_ENTRY_COUNT` holds; caller receives `Err(invalid("oracle price index is out of range"))` | `usize::from(value) >= SCOPE_PRICE_ENTRY_COUNT` | `crates/data/shared/src/oracle.rs:59` | input with `usize::from(value) >= SCOPE_PRICE_ENTRY_COUNT` true | impure ; partial: external read SCOPE_PRICE_ENTRY_COUNT |
| `B03` | propagate error | when `u16::deserialize(deserializer)?` fails; the error from `u16::deserialize(deserializer)` is propagated | `u16::deserialize(deserializer)?` | `crates/data/shared/src/oracle.rs:84` | dependency returns Err for `u16::deserialize(deserializer)?` | impure ; partial: helper deserialize |
| `B04` | propagate error | when `require_canonical_address(&expected_address)?` fails; the error from `require_canonical_address(&expected_address)` is propagated | `require_canonical_address(&expected_address)?` | `crates/data/shared/src/oracle.rs:115` | dependency returns Err for `require_canonical_address(&expected_address)?` | impure ; partial: helper require_canonical_address |
| `B05` | propagate error | when `require_canonical_address(&actual_address)?` fails; the error from `require_canonical_address(&actual_address)` is propagated | `require_canonical_address(&actual_address)?` | `crates/data/shared/src/oracle.rs:116` | dependency returns Err for `require_canonical_address(&actual_address)?` | impure ; partial: helper require_canonical_address |
| `B06` | propagate error | when `require_canonical_address(&owner)?` fails; the error from `require_canonical_address(&owner)` is propagated | `require_canonical_address(&owner)?` | `crates/data/shared/src/oracle.rs:117` | dependency returns Err for `require_canonical_address(&owner)?` | impure ; partial: helper require_canonical_address |
| `B07` | data len guard | when `data.len() > MAX_ACCOUNT_DATA_BYTES` holds; caller receives `Err(invalid("oracle account data exceeds supported size"))` | `data.len() > MAX_ACCOUNT_DATA_BYTES` | `crates/data/shared/src/oracle.rs:118` | input with `data.len() > MAX_ACCOUNT_DATA_BYTES` true | impure ; partial: external read MAX_ACCOUNT_DATA_BYTES |
| `B08` | indices is_empty guard | when `indices.is_empty()` holds; caller receives `Err(invalid("oracle feed view requires at least one index"))` | `indices.is_empty()` | `crates/data/shared/src/oracle.rs:121` | input with `indices.is_empty()` true | pure |
| `B09` | seen insert guard | when `!seen.insert(*index)` holds; caller receives `Err(invalid("oracle feed view contains duplicate indices"))` | `!seen.insert(*index)` | `crates/data/shared/src/oracle.rs:126` | input with `!seen.insert(*index)` true | impure ; partial: external read index |
| `B10` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `Err(SafeError::new( SafeErrorCode::UnsupportedSource, "only mainnet-beta is supported", ))` | `network != Network::MainnetBeta` | `crates/data/shared/src/oracle.rs:194` | input with `network != Network::MainnetBeta` true | pure |
| `B11` | batch_slot get guard | when `batch_slot.get() == 0` holds; caller receives `Err(invalid("oracle decode batch slot is required"))` | `batch_slot.get() == 0` | `crates/data/shared/src/oracle.rs:200` | input with `batch_slot.get() == 0` true | pure |
| `B12` | feeds is_empty guard | when `feeds.is_empty()` holds; caller receives `Err(invalid("oracle decode input requires at least one feed"))` | `feeds.is_empty()` | `crates/data/shared/src/oracle.rs:203` | input with `feeds.is_empty()` true | pure |
| `B13` | expected_seen insert guard | when `!expected_seen.insert(feed.expected_address().as_str().to_string())` holds; caller receives `Err(invalid("oracle decode input contains duplicate feeds"))` | `!expected_seen.insert(feed.expected_address().as_str().to_string())` | `crates/data/shared/src/oracle.rs:209` | input with `!expected_seen.insert(feed.expected_address().as_str().to_s…` true | impure ; partial: external read feed |
| `B14` | actual_seen insert guard | when `!actual_seen.insert(feed.actual_address().as_str().to_string())` holds; caller receives `Err(invalid("oracle decode input contains duplicate accounts"))` | `!actual_seen.insert(feed.actual_address().as_str().to_string())` | `crates/data/shared/src/oracle.rs:212` | input with `!actual_seen.insert(feed.actual_address().as_str().to_strin…` true | impure ; partial: external read feed |
| `B15` | feed guard | when `let Some(feed) = &feed` holds; takes this branch and continues with the branch result | `let Some(feed) = &feed` | `crates/data/shared/src/oracle.rs:283` | input with `let Some(feed) = &feed` true | pure |
| `B16` | propagate error | when `require_canonical_address(feed)?` fails; the error from `require_canonical_address(feed)` is propagated | `require_canonical_address(feed)?` | `crates/data/shared/src/oracle.rs:284` | dependency returns Err for `require_canonical_address(feed)?` | impure ; partial: helper require_canonical_address |
| `B17` | propagate error | when `require_canonical_address(&feed)?` fails; the error from `require_canonical_address(&feed)` is propagated | `require_canonical_address(&feed)?` | `crates/data/shared/src/oracle.rs:344` | dependency returns Err for `require_canonical_address(&feed)?` | impure ; partial: helper require_canonical_address |
| `B18` | batch_slot get guard | when `batch_slot.get() == 0` holds; caller receives `Err(invalid("oracle price fact requires a batch slot"))` | `batch_slot.get() == 0` | `crates/data/shared/src/oracle.rs:345` | input with `batch_slot.get() == 0` true | pure |
| `B19` | value guard | when `value == 0` holds; caller receives `Err(invalid("oracle price value must be positive"))` | `value == 0` | `crates/data/shared/src/oracle.rs:348` | input with `value == 0` true | pure |
| `B20` | unix_timestamp guard | when `unix_timestamp == 0` holds; caller receives `Err(invalid("oracle publication time must be positive"))` | `unix_timestamp == 0` | `crates/data/shared/src/oracle.rs:351` | input with `unix_timestamp == 0` true | pure |
| `B21` | last_updated_slot get guard | when `last_updated_slot.get() > batch_slot.get()` holds; caller receives `Err(invalid("oracle update slot must not exceed the batch slot"))` | `last_updated_slot.get() > batch_slot.get()` | `crates/data/shared/src/oracle.rs:354` | input with `last_updated_slot.get() > batch_slot.get()` true | pure |
| `B22` | usage PositionPlanUsage guard | when `usage != PositionPlanUsage::SimulationOnly` holds; caller receives `Err(invalid("scope price facts are simulation-only"))` | `usage != PositionPlanUsage::SimulationOnly` | `crates/data/shared/src/oracle.rs:357` | input with `usage != PositionPlanUsage::SimulationOnly` true | pure |
| `B23` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `Err(SafeError::new( SafeErrorCode::UnsupportedSource, "only mainnet-beta is supported", ))` | `network != Network::MainnetBeta` | `crates/data/shared/src/oracle.rs:434` | input with `network != Network::MainnetBeta` true | pure |
| `B24` | batch_slot get guard | when `batch_slot.get() == 0` holds; caller receives `Err(invalid("oracle facts require a batch slot"))` | `batch_slot.get() == 0` | `crates/data/shared/src/oracle.rs:440` | input with `batch_slot.get() == 0` true | pure |
| `B25` | usage PositionPlanUsage guard | when `usage != PositionPlanUsage::SimulationOnly` holds; caller receives `Err(invalid("scope oracle facts are simulation-only"))` | `usage != PositionPlanUsage::SimulationOnly` | `crates/data/shared/src/oracle.rs:443` | input with `usage != PositionPlanUsage::SimulationOnly` true | pure |
| `B26` | facts is_empty guard | when `facts.is_empty()` holds; caller receives `Err(invalid("oracle facts require at least one price entry"))` | `facts.is_empty()` | `crates/data/shared/src/oracle.rs:446` | input with `facts.is_empty()` true | pure |
| `B27` | fact batch_slot guard | when `fact.batch_slot() != batch_slot` holds; caller receives `Err(invalid("oracle fact batch slot disagrees with facts batch"))` | `fact.batch_slot() != batch_slot` | `crates/data/shared/src/oracle.rs:451` | input with `fact.batch_slot() != batch_slot` true | impure ; partial: external read fact |
| `B28` | fact usage guard | when `fact.usage() != PositionPlanUsage::SimulationOnly` holds; caller receives `Err(invalid("oracle fact must be simulation-only"))` | `fact.usage() != PositionPlanUsage::SimulationOnly` | `crates/data/shared/src/oracle.rs:454` | input with `fact.usage() != PositionPlanUsage::SimulationOnly` true | impure ; partial: external read fact |
| `B29` | seen insert guard | when `!seen.insert((fact.feed().as_str().to_string(), fact.index().get()))` holds; caller receives `Err(invalid("oracle facts contain duplicate feed positions"))` | `!seen.insert((fact.feed().as_str().to_string(), fact.index().get()))` | `crates/data/shared/src/oracle.rs:457` | input with `!seen.insert((fact.feed().as_str().to_string(), fact.index(…` true | impure ; partial: external read fact |
| `B45` | Deposit arm | value matches `PositionAction::Deposit(value)`; arm yields `AmountSpec::LiquidityBaseUnits(value.get())` | `PositionAction::Deposit(value)` | `crates/data/shared/src/position.rs:244` | a value like `PositionAction::Deposit(value)` | state |
| `B46` | Collateral arm | value matches `PositionAction::Withdraw(WithdrawAmount::Collateral(value))`; enters this arm and continues | `PositionAction::Withdraw(WithdrawAmount::Collateral(value))` | `crates/data/shared/src/position.rs:245` | a value like `PositionAction::Withdraw(WithdrawAmount::Collateral(value))` | state |
| `B47` | All) arm | value matches `PositionAction::Withdraw(WithdrawAmount::All)`; arm yields `AmountSpec::AllCollateral` | `PositionAction::Withdraw(WithdrawAmount::All)` | `crates/data/shared/src/position.rs:248` | a value like `PositionAction::Withdraw(WithdrawAmount::All)` | state |
| `B48` | Repay arm | value matches `PositionAction::Repay(value)`; arm yields `AmountSpec::LiquidityBaseUnits(value.get())` | `PositionAction::Repay(value)` | `crates/data/shared/src/position.rs:249` | a value like `PositionAction::Repay(value)` | state |
| `B49` | Borrow arm | value matches `PositionAction::Borrow(value)`; arm yields `AmountSpec::LiquidityBaseUnits(value.get()), } }` | `PositionAction::Borrow(value)` | `crates/data/shared/src/position.rs:250` | a value like `PositionAction::Borrow(value)` | state |
| `B92` | propagate error | when `require_canonical_address(&scanned_program)?` fails; the error from `require_canonical_address(&scanned_program)` is propagated | `require_canonical_address(&scanned_program)?` | `crates/data/shared/src/position.rs:763` | dependency returns Err for `require_canonical_address(&scanned_program)?` | impure ; partial: helper require_canonical_address |
| `B93` | min_context_slot get guard | when `min_context_slot.get() == 0 \|\| scan_slot.get() == 0` holds; caller receives `Err(invalid("snapshot context slots are required"))` | `min_context_slot.get() == 0 \|\| scan_slot.get() == 0` | `crates/data/shared/src/position.rs:764` | input with `min_context_slot.get() == 0 \|\| scan_slot.get() == 0` true | pure |
| `B94` | min_context_slot get guard | when `min_context_slot.get() < scan_slot.get()` holds; caller receives `Err(invalid("evidence floor is below the scan slot"))` | `min_context_slot.get() < scan_slot.get()` | `crates/data/shared/src/position.rs:767` | input with `min_context_slot.get() < scan_slot.get()` true | pure |
| `B95` | scan_complete guard | when `!scan_complete` holds; caller receives `Err(invalid("snapshot scan must be complete"))` | `!scan_complete` | `crates/data/shared/src/position.rs:770` | input with `!scan_complete` true | pure |
| `B96` | accounts_consistent guard | when `!accounts_consistent` holds; caller receives `Err(invalid("snapshot accounts must be consistent"))` | `!accounts_consistent` | `crates/data/shared/src/position.rs:773` | input with `!accounts_consistent` true | pure |
| `B97` | scan_pages guard | when `scan_pages == 0` holds; caller receives `Err(invalid("snapshot scan must include at least one page"))` | `scan_pages == 0` | `crates/data/shared/src/position.rs:776` | input with `scan_pages == 0` true | pure |
| `B98` | accounts_read guard | when `accounts_read == 0` holds; caller receives `Err(invalid("snapshot must include accounts"))` | `accounts_read == 0` | `crates/data/shared/src/position.rs:779` | input with `accounts_read == 0` true | pure |
| `B410` | propagate error | when `String::deserialize(deserializer)?` fails; the error from `String::deserialize(deserializer)` is propagated | `String::deserialize(deserializer)?` | `crates/data/shared/src/position.rs:4136` | dependency returns Err for `String::deserialize(deserializer)?` | impure ; partial: helper deserialize |
| `B411` | "mainnet-beta" arm | value matches `"mainnet-beta" \| "mainnet_beta"`; arm yields `Ok(Network::MainnetBeta), "devnet" => Ok(Network::Devnet), "testnet" => Ok(Network::Testnet)` | `"mainnet-beta" \| "mainnet_beta"` | `crates/data/shared/src/position.rs:4138` | a value like `"mainnet-beta" \| "mainnet_beta"` | pure |
| `B412` | "devnet" arm | value matches `"devnet"`; arm yields `Ok(Network::Devnet), "testnet" => Ok(Network::Testnet)` | `"devnet"` | `crates/data/shared/src/position.rs:4139` | a value like `"devnet"` | pure |
| `B413` | "testnet" arm | value matches `"testnet"`; arm yields `Ok(Network::Testnet)` | `"testnet"` | `crates/data/shared/src/position.rs:4140` | a value like `"testnet"` | pure |
| `B414` | default arm | value matches `_`; arm yields `Err(serde::de::Error::custom("unsupported network name")), } }` | `_` | `crates/data/shared/src/position.rs:4141` | a value like `_` | pure |
| `B463` | policy_version PolicyVersion guard | when `policy_version != PolicyVersion(POSITION_POLICY_VERSION)` holds; caller receives `Err(invalid("unsupported position policy version"))` | `policy_version != PolicyVersion(POSITION_POLICY_VERSION)` | `crates/data/shared/src/position.rs:4455` | input with `policy_version != PolicyVersion(POSITION_POLICY_VERSION)` true | impure ; partial: external read POSITION_POLICY_VERSION |
| `B464` | wallet expected_signer guard | when `let (Some(wallet), Some(expected_signer)) = (&wallet, &expected_signer)` holds; caller receives `Err(invalid("expected signer must equal the wallet"))` | `let (Some(wallet), Some(expected_signer)) = (&wallet, &expected_signer)` | `crates/data/shared/src/position.rs:4458` | input with `let (Some(wallet), Some(expected_signer)) = (&wallet, &expe…` true | pure |
| `B465` | wallet expected_signer guard | when `wallet != expected_signer` holds; caller receives `Err(invalid("expected signer must equal the wallet"))` | `wallet != expected_signer` | `crates/data/shared/src/position.rs:4459` | input with `wallet != expected_signer` true | pure |
| `B466` | market guard | when `let Some(market) = &market` holds; takes this branch and continues with the branch result | `let Some(market) = &market` | `crates/data/shared/src/position.rs:4463` | input with `let Some(market) = &market` true | pure |
| `B467` | propagate error | when `require_canonical_address(market)?` fails; the error from `require_canonical_address(market)` is propagated | `require_canonical_address(market)?` | `crates/data/shared/src/position.rs:4464` | dependency returns Err for `require_canonical_address(market)?` | impure ; partial: helper require_canonical_address |
| `B468` | reserve guard | when `let Some(reserve) = &reserve` holds; takes this branch and continues with the branch result | `let Some(reserve) = &reserve` | `crates/data/shared/src/position.rs:4466` | input with `let Some(reserve) = &reserve` true | pure |
| `B469` | propagate error | when `require_canonical_address(reserve)?` fails; the error from `require_canonical_address(reserve)` is propagated | `require_canonical_address(reserve)?` | `crates/data/shared/src/position.rs:4467` | dependency returns Err for `require_canonical_address(reserve)?` | impure ; partial: helper require_canonical_address |
| `B470` | mint guard | when `let Some(mint) = &mint` holds; takes this branch and continues with the branch result | `let Some(mint) = &mint` | `crates/data/shared/src/position.rs:4469` | input with `let Some(mint) = &mint` true | pure |
| `B471` | propagate error | when `require_canonical_mint(mint)?` fails; the error from `require_canonical_mint(mint)` is propagated | `require_canonical_mint(mint)?` | `crates/data/shared/src/position.rs:4470` | dependency returns Err for `require_canonical_mint(mint)?` | impure ; partial: helper require_canonical_mint |
| `B472` | obligation guard | when `let Some(obligation) = &obligation` holds; takes this branch and continues with the branch result | `let Some(obligation) = &obligation` | `crates/data/shared/src/position.rs:4472` | input with `let Some(obligation) = &obligation` true | pure |
| `B473` | propagate error | when `require_canonical_address(obligation)?` fails; the error from `require_canonical_address(obligation)` is propagated | `require_canonical_address(obligation)?` | `crates/data/shared/src/position.rs:4473` | dependency returns Err for `require_canonical_address(obligation)?` | impure ; partial: helper require_canonical_address |
| `B474` | action guard | when `let Some(action) = action` holds; caller receives `Err(invalid("refusal action does not match the command"))` | `let Some(action) = action` | `crates/data/shared/src/position.rs:4475` | input with `let Some(action) = action` true | pure |
| `B475` | action command guard | when `action.command() != command` holds; caller receives `Err(invalid("refusal action does not match the command"))` | `action.command() != command` | `crates/data/shared/src/position.rs:4476` | input with `action.command() != command` true | impure ; partial: helper command |
| `B476` | next_action guard | when `let Some(next_action) = &next_action` holds; caller receives `Err(invalid("report next action must not be empty"))` | `let Some(next_action) = &next_action` | `crates/data/shared/src/position.rs:4480` | input with `let Some(next_action) = &next_action` true | pure |
| `B477` | next_action is_empty guard | when `next_action.is_empty()` holds; caller receives `Err(invalid("report next action must not be empty"))` | `next_action.is_empty()` | `crates/data/shared/src/position.rs:4481` | input with `next_action.is_empty()` true | pure |
| `B478` | essential_missing guard | when `!essential_missing` holds; caller receives `Err(invalid( "early refusal variant requires at least one unknown plan identity field", ))` | `!essential_missing` | `crates/data/shared/src/position.rs:4491` | input with `!essential_missing` true | pure |
| `B479` | wallet is_none guard | when `wallet.is_none()` holds; takes this branch and continues with the branch result | `wallet.is_none()` | `crates/data/shared/src/position.rs:4497` | input with `wallet.is_none()` true | pure |
| `B480` | expected_signer is_none guard | when `expected_signer.is_none()` holds; takes this branch and continues with the branch result | `expected_signer.is_none()` | `crates/data/shared/src/position.rs:4500` | input with `expected_signer.is_none()` true | pure |
| `B481` | market is_none guard | when `market.is_none()` holds; takes this branch and continues with the branch result | `market.is_none()` | `crates/data/shared/src/position.rs:4503` | input with `market.is_none()` true | pure |
| `B482` | obligation is_none guard | when `obligation.is_none()` holds; takes this branch and continues with the branch result | `obligation.is_none()` | `crates/data/shared/src/position.rs:4506` | input with `obligation.is_none()` true | pure |
| `B483` | action is_none guard | when `action.is_none()` holds; takes this branch and continues with the branch result | `action.is_none()` | `crates/data/shared/src/position.rs:4509` | input with `action.is_none()` true | pure |
| `B484` | reserve is_none guard | when `reserve.is_none()` holds; takes this branch and continues with the branch result | `reserve.is_none()` | `crates/data/shared/src/position.rs:4513` | input with `reserve.is_none()` true | pure |
| `B485` | mint is_none guard | when `mint.is_none()` holds; takes this branch and continues with the branch result | `mint.is_none()` | `crates/data/shared/src/position.rs:4516` | input with `mint.is_none()` true | pure |
| `B486` | next_action is_none guard | when `next_action.is_none()` holds; takes this branch and continues with the branch result | `next_action.is_none()` | `crates/data/shared/src/position.rs:4528` | input with `next_action.is_none()` true | pure |
| `B487` | entry field guard | when `entry.field().is_empty() \|\| entry.reason().is_empty()` holds; caller receives `Err(invalid("field reason must name a field and reason"))` | `entry.field().is_empty() \|\| entry.reason().is_empty()` | `crates/data/shared/src/position.rs:4533` | input with `entry.field().is_empty() \|\| entry.reason().is_empty()` true | impure ; partial: external read entry |
| `B488` | EARLY_REFUSAL_REASON_FIELDS contains gu… | when `!EARLY_REFUSAL_REASON_FIELDS.contains(&entry.field())` holds; caller receives `Err(invalid("early refusal reason names an unknown field"))` | `!EARLY_REFUSAL_REASON_FIELDS.contains(&entry.field())` | `crates/data/shared/src/position.rs:4536` | input with `!EARLY_REFUSAL_REASON_FIELDS.contains(&entry.field())` true | impure ; partial: external read EARLY_REFUSAL_REASON_FIELDS,entry |
| `B489` | provided_reasons insert guard | when `!provided_reasons.insert(entry.field())` holds; caller receives `Err(invalid("duplicate report field reason"))` | `!provided_reasons.insert(entry.field())` | `crates/data/shared/src/position.rs:4539` | input with `!provided_reasons.insert(entry.field())` true | impure ; partial: external read entry |
| `B490` | provided_reasons expected_reasons guard | when `provided_reasons != expected_reasons` holds; caller receives `Err(invalid( "early refusal missing reasons must cover exactly the null fields", ))` | `provided_reasons != expected_reasons` | `crates/data/shared/src/position.rs:4543` | input with `provided_reasons != expected_reasons` true | pure |
| `B491` | Some arm | value matches `Some(action)`; arm yields `Some(PositionAmount::from_action(action)?)` | `Some(action)` | `crates/data/shared/src/position.rs:4549` | a value like `Some(action)` | pure |
| `B492` | propagate error | when `PositionAmount::from_action(action)?` fails; the error from `PositionAmount::from_action(action)` is propagated | `PositionAmount::from_action(action)?` | `crates/data/shared/src/position.rs:4549` | dependency returns Err for `PositionAmount::from_action(action)?` | impure ; partial: helper from_action |
| `B493` | None arm | value matches `None`; arm yields `None, }; Ok(Self { schema_version: FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION)` | `None` | `crates/data/shared/src/position.rs:4550` | a value like `None` | pure |
| `B509` | is_empty chars guard | when `input.is_empty() \|\| input.chars().any(\|c\| c.is_whitespace())` holds; caller receives `Err(AddressError::InvalidPublicAddress)` | `input.is_empty() \|\| input.chars().any(\|c\| c.is_whitespace())` | `crates/data/shared/src/shapes.rs:50` | input with `input.is_empty() \|\| input.chars().any(\|c\| c.is_whitespace())` true | impure ; partial: helper chars |
| `B510` | chars any guard | when `input.chars().any( \|c\| !matches!(c, '1'..='9' \| 'A'..='H' \| 'J'..='N' \| 'P'..='Z' \| 'a'..='k' \| 'm'…` holds; caller receives `Err(AddressError::InvalidPublicAddress)` | `input.chars().any(             \|c\| !matches!(c, '1'..='9' \| 'A'..='H' \| 'J'..='N' \| 'P'..='Z' \| 'a'..='k' \| 'm'..='z'),         )` | `crates/data/shared/src/shapes.rs:55` | input with `input.chars().any( \|c\| !matches!(c, '1'..='9' \| 'A'..='H' \|…` true | impure ; partial: helper chars |
| `B511` | propagate error | when `bs58::decode(input) .into_vec() .map_err(\|_\| AddressError::InvalidPublicAddress)?` fails; the error from `bs58::decode(input) .into_vec() .map_err(\|_\| AddressError::…` is propagated | `bs58::decode(input)             .into_vec()             .map_err(\|_\| AddressError::InvalidPublicAddress)?` | `crates/data/shared/src/shapes.rs:60` | dependency returns Err for `bs58::decode(input) .into_vec() .map_err(\|_\| AddressError::InvalidPub…` | impure ; partial: helper closure_expression |
| `B512` | propagate error | when `decoded .try_into() .map_err(\|_\| AddressError::InvalidPublicAddress)?` fails; the error from `decoded .try_into() .map_err(\|_\| AddressError::InvalidPubli…` is propagated | `decoded             .try_into()             .map_err(\|_\| AddressError::InvalidPublicAddress)?` | `crates/data/shared/src/shapes.rs:63` | dependency returns Err for `decoded .try_into() .map_err(\|_\| AddressError::InvalidPublicAddress)?` | impure ; partial: helper closure_expression |
| `B513` | canonical guard | when `canonical != input` holds; caller receives `Err(AddressError::InvalidPublicAddress)` | `canonical != input` | `crates/data/shared/src/shapes.rs:67` | input with `canonical != input` true | pure |
| `B514` | propagate error | when `String::deserialize(deserializer)?` fails; the error from `String::deserialize(deserializer)` is propagated | `String::deserialize(deserializer)?` | `crates/data/shared/src/shapes.rs:120` | dependency returns Err for `String::deserialize(deserializer)?` | impure ; partial: helper deserialize |
| `B515` | MainnetBeta arm | value matches `Network::MainnetBeta`; arm yields `"mainnet-beta"` | `Network::MainnetBeta` | `crates/data/shared/src/shapes.rs:140` | a value like `Network::MainnetBeta` | state |
| `B516` | Devnet arm | value matches `Network::Devnet`; arm yields `"devnet"` | `Network::Devnet` | `crates/data/shared/src/shapes.rs:141` | a value like `Network::Devnet` | state |
| `B517` | Testnet arm | value matches `Network::Testnet`; arm yields `"testnet", } } }` | `Network::Testnet` | `crates/data/shared/src/shapes.rs:142` | a value like `Network::Testnet` | state |
| `B518` | "mainnet-beta" arm | value matches `"mainnet-beta"`; arm yields `Ok(Network::MainnetBeta), "devnet" => Ok(Network::Devnet), "testnet" => Ok(Network::Testnet)` | `"mainnet-beta"` | `crates/data/shared/src/shapes.rs:158` | a value like `"mainnet-beta"` | pure |
| `B519` | "devnet" arm | value matches `"devnet"`; arm yields `Ok(Network::Devnet), "testnet" => Ok(Network::Testnet)` | `"devnet"` | `crates/data/shared/src/shapes.rs:159` | a value like `"devnet"` | pure |
| `B520` | "testnet" arm | value matches `"testnet"`; arm yields `Ok(Network::Testnet)` | `"testnet"` | `crates/data/shared/src/shapes.rs:160` | a value like `"testnet"` | pure |
| `B521` | default arm | value matches `_`; arm yields `Err(SafeError::new( SafeErrorCode::InvalidInput, "unsupported network name", ))` | `_` | `crates/data/shared/src/shapes.rs:161` | a value like `_` | pure |
| `B522` | is_exact_decimal text guard | when `is_exact_decimal(&text)` holds; takes this branch and continues with the branch result | `is_exact_decimal(&text)` | `crates/data/shared/src/shapes.rs:318` | input with `is_exact_decimal(&text)` true | impure ; partial: helper is_exact_decimal |
| `B523` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(is_exact_decimal(&text))` | `crates/data/shared/src/shapes.rs:320` | input that matches none of the earlier predicates | impure ; partial: helper is_exact_decimal |
| `B524` | body is_empty guard | when `body.is_empty()` holds; caller receives `false` | `body.is_empty()` | `crates/data/shared/src/shapes.rs:335` | input with `body.is_empty()` true | pure |
| `B525` | parts next guard | when `parts.next().is_some()` holds; caller receives `false` | `parts.next().is_some()` | `crates/data/shared/src/shapes.rs:341` | input with `parts.next().is_some()` true | impure ; partial: helper next |
| `B526` | digits_only integer guard | when `!digits_only(integer)` holds; caller receives `false` | `!digits_only(integer)` | `crates/data/shared/src/shapes.rs:345` | input with `!digits_only(integer)` true | impure ; partial: helper digits_only |
| `B527` | None arm | value matches `None`; arm yields `true` | `None` | `crates/data/shared/src/shapes.rs:349` | a value like `None` | pure |
| `B528` | Some arm | value matches `Some(frac)`; arm yields `digits_only(frac), } }` | `Some(frac)` | `crates/data/shared/src/shapes.rs:350` | a value like `Some(frac)` | pure |
| `B529` | propagate error | when `String::deserialize(deserializer)?` fails; the error from `String::deserialize(deserializer)` is propagated | `String::deserialize(deserializer)?` | `crates/data/shared/src/shapes.rs:368` | dependency returns Err for `String::deserialize(deserializer)?` | impure ; partial: helper deserialize |
| `B530` | Bound arm | value matches `BindingState::Bound(wallet)`; arm yields `Some(wallet)` | `BindingState::Bound(wallet)` | `crates/data/shared/src/shapes.rs:468` | a value like `BindingState::Bound(wallet)` | state |
| `B531` | Cleared arm | value matches `BindingState::Unbound \| BindingState::Cleared`; arm yields `None, } } }` | `BindingState::Unbound \| BindingState::Cleared` | `crates/data/shared/src/shapes.rs:469` | a value like `BindingState::Unbound \| BindingState::Cleared` | state |
| `B532` | Lending arm | value matches `PortfolioSection::Lending`; arm yields `"lending"` | `PortfolioSection::Lending` | `crates/data/shared/src/shapes.rs:532` | a value like `PortfolioSection::Lending` | state |
| `B533` | Multiply arm | value matches `PortfolioSection::Multiply`; arm yields `"multiply"` | `PortfolioSection::Multiply` | `crates/data/shared/src/shapes.rs:533` | a value like `PortfolioSection::Multiply` | state |
| `B534` | Leverage arm | value matches `PortfolioSection::Leverage`; arm yields `"leverage"` | `PortfolioSection::Leverage` | `crates/data/shared/src/shapes.rs:534` | a value like `PortfolioSection::Leverage` | state |
| `B535` | Earn arm | value matches `PortfolioSection::Earn`; arm yields `"earn"` | `PortfolioSection::Earn` | `crates/data/shared/src/shapes.rs:535` | a value like `PortfolioSection::Earn` | state |
| `B536` | PrivateCredit arm | value matches `PortfolioSection::PrivateCredit`; arm yields `"privateCredit"` | `PortfolioSection::PrivateCredit` | `crates/data/shared/src/shapes.rs:536` | a value like `PortfolioSection::PrivateCredit` | state |
| `B537` | Liquidity arm | value matches `PortfolioSection::Liquidity`; arm yields `"liquidity"` | `PortfolioSection::Liquidity` | `crates/data/shared/src/shapes.rs:537` | a value like `PortfolioSection::Liquidity` | state |
| `B538` | Staking arm | value matches `PortfolioSection::Staking`; arm yields `"staking"` | `PortfolioSection::Staking` | `crates/data/shared/src/shapes.rs:538` | a value like `PortfolioSection::Staking` | state |
| `B539` | WithdrawTickets arm | value matches `PortfolioSection::WithdrawTickets`; arm yields `"withdrawTickets", } } }` | `PortfolioSection::WithdrawTickets` | `crates/data/shared/src/shapes.rs:539` | a value like `PortfolioSection::WithdrawTickets` | state |
| `B540` | Deposit arm | value matches `Direction::Deposit`; arm yields `"deposit"` | `Direction::Deposit` | `crates/data/shared/src/shapes.rs:581` | a value like `Direction::Deposit` | state |
| `B541` | Borrow arm | value matches `Direction::Borrow`; arm yields `"borrow"` | `Direction::Borrow` | `crates/data/shared/src/shapes.rs:582` | a value like `Direction::Borrow` | state |
| `B542` | Share arm | value matches `Direction::Share`; arm yields `"share"` | `Direction::Share` | `crates/data/shared/src/shapes.rs:583` | a value like `Direction::Share` | state |
| `B543` | TokenA arm | value matches `Direction::TokenA`; arm yields `"token_a"` | `Direction::TokenA` | `crates/data/shared/src/shapes.rs:584` | a value like `Direction::TokenA` | state |
| `B544` | TokenB arm | value matches `Direction::TokenB`; arm yields `"token_b"` | `Direction::TokenB` | `crates/data/shared/src/shapes.rs:585` | a value like `Direction::TokenB` | state |
| `B545` | Staked arm | value matches `Direction::Staked`; arm yields `"staked"` | `Direction::Staked` | `crates/data/shared/src/shapes.rs:586` | a value like `Direction::Staked` | state |
| `B546` | Unstaked arm | value matches `Direction::Unstaked`; arm yields `"unstaked"` | `Direction::Unstaked` | `crates/data/shared/src/shapes.rs:587` | a value like `Direction::Unstaked` | state |
| `B547` | Reward arm | value matches `Direction::Reward`; arm yields `"reward"` | `Direction::Reward` | `crates/data/shared/src/shapes.rs:588` | a value like `Direction::Reward` | state |
| `B548` | Ticket arm | value matches `Direction::Ticket`; arm yields `"ticket", } } }` | `Direction::Ticket` | `crates/data/shared/src/shapes.rs:589` | a value like `Direction::Ticket` | state |
| `B549` | Ed25519 arm | value matches `SignatureScheme::Ed25519`; arm yields `"ed25519", } } }` | `SignatureScheme::Ed25519` | `crates/data/shared/src/signer.rs:55` | a value like `SignatureScheme::Ed25519` | state |
| `B550` | OpenSsl arm | value matches `SignerProvider::OpenSsl`; arm yields `"openssl"` | `SignerProvider::OpenSsl` | `crates/data/shared/src/signer.rs:75` | a value like `SignerProvider::OpenSsl` | state |
| `B551` | Hardware arm | value matches `SignerProvider::Hardware`; arm yields `"hardware", } } }` | `SignerProvider::Hardware` | `crates/data/shared/src/signer.rs:76` | a value like `SignerProvider::Hardware` | state |
| `B552` | protocol_version network_supported guard | when `protocol_version == 0 \|\| network_supported.is_empty()` holds; caller receives `Err(invalid("signer identity is incomplete"))` | `protocol_version == 0 \|\| network_supported.is_empty()` | `crates/data/shared/src/signer.rs:114` | input with `protocol_version == 0 \|\| network_supported.is_empty()` true | pure |
| `B553` | request_id is_empty guard | when `request_id.0.is_empty() \|\| message_bytes.is_empty() \|\| message_bytes.len() > MAX_TRANSACTION_BYTES …` holds; caller receives `Err(invalid("sign message request is incomplete"))` | `request_id.0.is_empty()             \|\| message_bytes.is_empty()             \|\| message_bytes.len() > MAX_TRANSACTION_BYTES             \|\| context.is_empty()             \|\| context.len() > 256` | `crates/data/shared/src/signer.rs:175` | input with `request_id.0.is_empty() \|\| message_bytes.is_empty() \|\| mess…` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B554` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `Err(SafeError::new( SafeErrorCode::UnsupportedSource, "only mainnet-beta is supported", ))` | `network != Network::MainnetBeta` | `crates/data/shared/src/signer.rs:183` | input with `network != Network::MainnetBeta` true | pure |
| `B555` | request_id is_empty guard | when `request_id.0.is_empty()` holds; caller receives `Err(invalid("signed message request id is required"))` | `request_id.0.is_empty()` | `crates/data/shared/src/signer.rs:236` | input with `request_id.0.is_empty()` true | pure |
| `B556` | max_frame_bytes guard | when `max_frame_bytes == 0` holds; caller receives `Err(invalid("signer frame limit must be non-zero"))` | `max_frame_bytes == 0` | `crates/data/shared/src/signer.rs:293` | input with `max_frame_bytes == 0` true | pure |
| `B573` | min_liquidity max_liquidity guard | when `min_liquidity > max_liquidity` holds; caller receives `Err(invalid("quote bounds are inverted"))` | `min_liquidity > max_liquidity` | `crates/data/shared/src/write.rs:554` | input with `min_liquidity > max_liquidity` true | pure |
| `B580` | bytes guard | when `bytes == 0` holds; caller receives `Err(invalid("rent account size must be non-zero"))` | `bytes == 0` | `crates/data/shared/src/write.rs:671` | input with `bytes == 0` true | pure |
| `B581` | max_lamports guard | when `max_lamports == 0` holds; caller receives `Err(invalid("fee bound must be non-zero"))` | `max_lamports == 0` | `crates/data/shared/src/write.rs:704` | input with `max_lamports == 0` true | pure |
| `B582` | max_lamports guard | when `max_lamports == 0` holds; caller receives `Err(invalid("rent bound must be non-zero"))` | `max_lamports == 0` | `crates/data/shared/src/write.rs:725` | input with `max_lamports == 0` true | pure |
| `B583` | is_empty chars guard | when `input.is_empty() \|\| input.chars().any(\|c\| !matches!(c, '1'..='9' \| 'A'..='H' \| 'J'..='N' \| 'P'..='Z…` holds; caller receives `Err(invalid("invalid signer public key"))` | `input.is_empty()             \|\| input.chars().any(\|c\| !matches!(c, '1'..='9' \| 'A'..='H' \| 'J'..='N' \| 'P'..='Z' \| 'a'..='k' \| 'm'..='z'))` | `crates/data/shared/src/write.rs:754` | input with `input.is_empty() \|\| input.chars().any(\|c\| !matches!(c, '1'.…` true | impure ; partial: helper chars |
| `B584` | propagate error | when `bs58::decode(input) .into_vec() .map_err(\|_\| invalid("invalid signer public key"))?` fails; the error from `bs58::decode(input) .into_vec() .map_err(\|_\| invalid("inval…` is propagated | `bs58::decode(input)             .into_vec()             .map_err(\|_\| invalid("invalid signer public key"))?` | `crates/data/shared/src/write.rs:759` | dependency returns Err for `bs58::decode(input) .into_vec() .map_err(\|_\| invalid("invalid signer …` | impure ; partial: helper closure_expression |
| `B585` | propagate error | when `decoded .try_into() .map_err(\|_\| invalid("invalid signer public key"))?` fails; the error from `decoded .try_into() .map_err(\|_\| invalid("invalid signer pu…` is propagated | `decoded             .try_into()             .map_err(\|_\| invalid("invalid signer public key"))?` | `crates/data/shared/src/write.rs:762` | dependency returns Err for `decoded .try_into() .map_err(\|_\| invalid("invalid signer public key")…` | impure ; partial: helper closure_expression |
| `B586` | canonical guard | when `canonical != input` holds; caller receives `Err(invalid("invalid signer public key"))` | `canonical != input` | `crates/data/shared/src/write.rs:766` | input with `canonical != input` true | pure |
| `B588` | is_empty len guard | when `input.is_empty() \|\| input.len() > 107 \|\| !input.starts_with('/') \|\| input.contains('\0') \|\| input.c…` holds; caller receives `Err(invalid("invalid signer socket path"))` | `input.is_empty()             \|\| input.len() > 107             \|\| !input.starts_with('/')             \|\| input.contains('\0')             \|\| input.chars().any(char::is_whitespace)` | `crates/data/shared/src/write.rs:831` | input with `input.is_empty() \|\| input.len() > 107 \|\| !input.starts_with…` true | impure ; partial: helper chars |
| `B590` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `Err(SafeError::new( SafeErrorCode::UnsupportedSource, "only mainnet-beta is supported", ))` | `network != Network::MainnetBeta` | `crates/data/shared/src/write.rs:922` | input with `network != Network::MainnetBeta` true | pure |
| `B591` | confirmation_nonce is_empty guard | when `confirmation_nonce.is_empty() \|\| confirmation_nonce.len() > 128` holds; caller receives `Err(invalid("confirmation nonce is required"))` | `confirmation_nonce.is_empty() \|\| confirmation_nonce.len() > 128` | `crates/data/shared/src/write.rs:928` | input with `confirmation_nonce.is_empty() \|\| confirmation_nonce.len() >…` true | pure |
| `B592` | market as_str guard | when `market.as_str().is_empty() \|\| obligation.as_str().is_empty() \|\| reserve.as_str().is_empty() \|\| liqu…` holds; caller receives `Err(invalid("write target is incomplete"))` | `market.as_str().is_empty()             \|\| obligation.as_str().is_empty()             \|\| reserve.as_str().is_empty()             \|\| liquidity_mint.0.is_empty()` | `crates/data/shared/src/write.rs:931` | input with `market.as_str().is_empty() \|\| obligation.as_str().is_empty(…` true | pure |
| `B593` | UseExisting arm | value matches `ObligationResolution::UseExisting { address } if address.as_str().is_empty()`; caller receives `Err(invalid("existing obligation address is required"))` | `ObligationResolution::UseExisting { address } if address.as_str().is_empty()` | `crates/data/shared/src/write.rs:939` | a value like `ObligationResolution::UseExisting { address } if address.as…` | impure ; partial: external read address |
| `B594` | CreateNew arm | value matches `ObligationResolution::CreateNew { pda, .. } if pda.as_str().is_empty()`; caller receives `Err(invalid("new obligation PDA is required"))` | `ObligationResolution::CreateNew { pda, .. } if pda.as_str().is_empty()` | `crates/data/shared/src/write.rs:942` | a value like `ObligationResolution::CreateNew { pda, .. } if pda.as_str()…` | impure ; partial: external read pda |
| `B595` | default arm | value matches `_`; enters this arm and continues | `_` | `crates/data/shared/src/write.rs:945` | a value like `_` | pure |
| `B600` | bytes is_empty guard | when `bytes.is_empty() \|\| bytes.len() > MAX_UNSIGNED_MESSAGE_BYTES` holds; caller receives `Err(invalid("unsigned message size is out of range"))` | `bytes.is_empty() \|\| bytes.len() > MAX_UNSIGNED_MESSAGE_BYTES` | `crates/data/shared/src/write.rs:1158` | input with `bytes.is_empty() \|\| bytes.len() > MAX_UNSIGNED_MESSAGE_BYTES` true | impure ; partial: external read MAX_UNSIGNED_MESSAGE_BYTES |
| `B606` | bytes is_empty guard | when `bytes.is_empty() \|\| bytes.len() > MAX_TRANSACTION_BYTES` holds; caller receives `Err(invalid("signed transaction size is out of range"))` | `bytes.is_empty() \|\| bytes.len() > MAX_TRANSACTION_BYTES` | `crates/data/shared/src/write.rs:1273` | input with `bytes.is_empty() \|\| bytes.len() > MAX_TRANSACTION_BYTES` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B617` | address as_str guard | when `address.as_str().is_empty()` holds; caller receives `Err(invalid("account meta address is required"))` | `address.as_str().is_empty()` | `crates/data/shared/src/write.rs:1366` | input with `address.as_str().is_empty()` true | pure |
| `B618` | program_id as_str guard | when `program_id.as_str().is_empty()` holds; caller receives `Err(invalid("instruction program id is required"))` | `program_id.as_str().is_empty()` | `crates/data/shared/src/write.rs:1407` | input with `program_id.as_str().is_empty()` true | pure |
| `B619` | instructions is_empty guard | when `instructions.is_empty() \|\| compute_unit_limit == 0` holds; caller receives `Err(invalid("transaction plan is incomplete"))` | `instructions.is_empty() \|\| compute_unit_limit == 0` | `crates/data/shared/src/write.rs:1462` | input with `instructions.is_empty() \|\| compute_unit_limit == 0` true | pure |
| `B758` | intent confirmation_nonce guard | when `intent.confirmation_nonce().is_empty()` holds; caller receives `Err(invalid("preview is incomplete"))` | `intent.confirmation_nonce().is_empty()` | `crates/data/shared/src/write.rs:2126` | input with `intent.confirmation_nonce().is_empty()` true | impure ; partial: helper confirmation_nonce |

## Selection paths

```mermaid
flowchart TD
  E0(["shared::require_canonical_address"])
  P1{"WalletAddress::parse(address.as_str()).is_err()<br/>crates/data/shared/src/oracle.rs:45"}
  B01["B01 WalletAddress parse guard"]
  E0 --> P1
  P1 -- "yes" --> B01
```

```mermaid
flowchart TD
  E0(["shared::new"])
  P1{"usize::from(value) &gt;= SCOPE_PRICE_ENTRY_COUNT<br/>crates/data/shared/src/oracle.rs:59"}
  B02["B02 usize from guard"]
  E0 --> P1
  P1 -- "yes" --> B02
  P2{"require_canonical_address(&amp;expected_address)?<br/>crates/data/shared/src/oracle.rs:115"}
  B04["B04 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B04
  P3{"require_canonical_address(&amp;actual_address)?<br/>crates/data/shared/src/oracle.rs:116"}
  B05["B05 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B05
  P4{"require_canonical_address(&amp;owner)?<br/>crates/data/shared/src/oracle.rs:117"}
  B06["B06 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B06
  P5{"data.len() &gt; MAX_ACCOUNT_DATA_BYTES<br/>crates/data/shared/src/oracle.rs:118"}
  B07["B07 data len guard"]
  E0 --> P5
  P5 -- "yes" --> B07
  P6{"indices.is_empty()<br/>crates/data/shared/src/oracle.rs:121"}
  B08["B08 indices is_empty guard"]
  E0 --> P6
  P6 -- "yes" --> B08
  P7{"!seen.insert(*index)<br/>crates/data/shared/src/oracle.rs:126"}
  B09["B09 seen insert guard"]
  E0 --> P7
  P7 -- "yes" --> B09
  P8{"network != Network::MainnetBeta<br/>crates/data/shared/src/oracle.rs:194"}
  B10["B10 network Network guard"]
  E0 --> P8
  P8 -- "yes" --> B10
  P9{"batch_slot.get() == 0<br/>crates/data/shared/src/oracle.rs:200"}
  B11["B11 batch_slot get guard"]
  E0 --> P9
  P9 -- "yes" --> B11
  P10{"feeds.is_empty()<br/>crates/data/shared/src/oracle.rs:203"}
  B12["B12 feeds is_empty guard"]
  E0 --> P10
  P10 -- "yes" --> B12
  P11{"!expected_seen.insert(feed.expected_address().as_str().to_string())<br/>crates/data/shared/src/oracle.rs:209"}
  B13["B13 expected_seen insert guard"]
  E0 --> P11
  P11 -- "yes" --> B13
  P12{"!actual_seen.insert(feed.actual_address().as_str().to_string())<br/>crates/data/shared/src/oracle.rs:212"}
  B14["B14 actual_seen insert guard"]
  E0 --> P12
  P12 -- "yes" --> B14
  P13{"let Some(feed) = &amp;feed<br/>crates/data/shared/src/oracle.rs:283"}
  B15["B15 feed guard"]
  E0 --> P13
  P13 -- "yes" --> B15
  P14{"require_canonical_address(feed)?<br/>crates/data/shared/src/oracle.rs:284"}
  B16["B16 propagate error"]
  E0 --> P14
  P14 -- "yes" --> B16
  P15{"require_canonical_address(&amp;feed)?<br/>crates/data/shared/src/oracle.rs:344"}
  B17["B17 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B17
  P16{"batch_slot.get() == 0<br/>crates/data/shared/src/oracle.rs:345"}
  B18["B18 batch_slot get guard"]
  E0 --> P16
  P16 -- "yes" --> B18
  P17{"value == 0<br/>crates/data/shared/src/oracle.rs:348"}
  B19["B19 value guard"]
  E0 --> P17
  P17 -- "yes" --> B19
  P18{"unix_timestamp == 0<br/>crates/data/shared/src/oracle.rs:351"}
  B20["B20 unix_timestamp guard"]
  E0 --> P18
  P18 -- "yes" --> B20
  P19{"last_updated_slot.get() &gt; batch_slot.get()<br/>crates/data/shared/src/oracle.rs:354"}
  B21["B21 last_updated_slot get guard"]
  E0 --> P19
  P19 -- "yes" --> B21
  P20{"usage != PositionPlanUsage::SimulationOnly<br/>crates/data/shared/src/oracle.rs:357"}
  B22["B22 usage PositionPlanUsage guard"]
  E0 --> P20
  P20 -- "yes" --> B22
  P21{"network != Network::MainnetBeta<br/>crates/data/shared/src/oracle.rs:434"}
  B23["B23 network Network guard"]
  E0 --> P21
  P21 -- "yes" --> B23
  P22{"batch_slot.get() == 0<br/>crates/data/shared/src/oracle.rs:440"}
  B24["B24 batch_slot get guard"]
  E0 --> P22
  P22 -- "yes" --> B24
  P23{"usage != PositionPlanUsage::SimulationOnly<br/>crates/data/shared/src/oracle.rs:443"}
  B25["B25 usage PositionPlanUsage guard"]
  E0 --> P23
  P23 -- "yes" --> B25
  P24{"facts.is_empty()<br/>crates/data/shared/src/oracle.rs:446"}
  B26["B26 facts is_empty guard"]
  E0 --> P24
  P24 -- "yes" --> B26
  P25{"fact.batch_slot() != batch_slot<br/>crates/data/shared/src/oracle.rs:451"}
  B27["B27 fact batch_slot guard"]
  E0 --> P25
  P25 -- "yes" --> B27
  P26{"fact.usage() != PositionPlanUsage::SimulationOnly<br/>crates/data/shared/src/oracle.rs:454"}
  B28["B28 fact usage guard"]
  E0 --> P26
  P26 -- "yes" --> B28
  P27{"!seen.insert((fact.feed().as_str().to_string(), fact.index().get()))<br/>crates/data/shared/src/oracle.rs:457"}
  B29["B29 seen insert guard"]
  E0 --> P27
  P27 -- "yes" --> B29
  P28{"protocol_version == 0 &#124;&#124; network_supported.is_empty()<br/>crates/data/shared/src/signer.rs:114"}
  B552["B552 protocol_version network_supported guard"]
  E0 --> P28
  P28 -- "yes" --> B552
  P29{"request_id.0.is_empty() &#124;&#124; message_bytes.is_empty() &#124;&#124; message_bytes.len() &gt; MAX_TRANSACTION_BYTES &#124;&#124; context.is_empty() &#124;&#124; context.len() &gt; 256<br/>crates/data/shared/src/signer.rs:175"}
  B553["B553 request_id is_empty guard"]
  E0 --> P29
  P29 -- "yes" --> B553
  P30{"network != Network::MainnetBeta<br/>crates/data/shared/src/signer.rs:183"}
  B554["B554 network Network guard"]
  E0 --> P30
  P30 -- "yes" --> B554
  P31{"request_id.0.is_empty()<br/>crates/data/shared/src/signer.rs:236"}
  B555["B555 request_id is_empty guard"]
  E0 --> P31
  P31 -- "yes" --> B555
  P32{"max_frame_bytes == 0<br/>crates/data/shared/src/signer.rs:293"}
  B556["B556 max_frame_bytes guard"]
  E0 --> P32
  P32 -- "yes" --> B556
  P33{"min_liquidity &gt; max_liquidity<br/>crates/data/shared/src/write.rs:554"}
  B573["B573 min_liquidity max_liquidity guard"]
  E0 --> P33
  P33 -- "yes" --> B573
  P34{"bytes == 0<br/>crates/data/shared/src/write.rs:671"}
  B580["B580 bytes guard"]
  E0 --> P34
  P34 -- "yes" --> B580
  P35{"max_lamports == 0<br/>crates/data/shared/src/write.rs:704"}
  B581["B581 max_lamports guard"]
  E0 --> P35
  P35 -- "yes" --> B581
  P36{"max_lamports == 0<br/>crates/data/shared/src/write.rs:725"}
  B582["B582 max_lamports guard"]
  E0 --> P36
  P36 -- "yes" --> B582
  P37{"network != Network::MainnetBeta<br/>crates/data/shared/src/write.rs:922"}
  B590["B590 network Network guard"]
  E0 --> P37
  P37 -- "yes" --> B590
  P38{"confirmation_nonce.is_empty() &#124;&#124; confirmation_nonce.len() &gt; 128<br/>crates/data/shared/src/write.rs:928"}
  B591["B591 confirmation_nonce is_empty guard"]
  E0 --> P38
  P38 -- "yes" --> B591
  P39{"market.as_str().is_empty() &#124;&#124; obligation.as_str().is_empty() &#124;&#124; reserve.as_str().is_empty() &#124;&#124; liquidity_mint.0.is_empty()<br/>crates/data/shared/src/write.rs:931"}
  B592["B592 market as_str guard"]
  E0 --> P39
  P39 -- "yes" --> B592
  P40{"ObligationResolution::UseExisting &#123; address &#125; if address.as_str().is_empty()<br/>crates/data/shared/src/write.rs:939"}
  B593["B593 UseExisting arm"]
  E0 --> P40
  P40 -- "yes" --> B593
  P41{"ObligationResolution::CreateNew &#123; pda, .. &#125; if pda.as_str().is_empty()<br/>crates/data/shared/src/write.rs:942"}
  B594["B594 CreateNew arm"]
  E0 --> P41
  P41 -- "yes" --> B594
  P42{"_<br/>crates/data/shared/src/write.rs:945"}
  B595["B595 default arm"]
  E0 --> P42
  P42 -- "yes" --> B595
  P43{"bytes.is_empty() &#124;&#124; bytes.len() &gt; MAX_UNSIGNED_MESSAGE_BYTES<br/>crates/data/shared/src/write.rs:1158"}
  B600["B600 bytes is_empty guard"]
  E0 --> P43
  P43 -- "yes" --> B600
  P44{"bytes.is_empty() &#124;&#124; bytes.len() &gt; MAX_TRANSACTION_BYTES<br/>crates/data/shared/src/write.rs:1273"}
  B606["B606 bytes is_empty guard"]
  E0 --> P44
  P44 -- "yes" --> B606
  P45{"address.as_str().is_empty()<br/>crates/data/shared/src/write.rs:1366"}
  B617["B617 address as_str guard"]
  E0 --> P45
  P45 -- "yes" --> B617
  P46{"program_id.as_str().is_empty()<br/>crates/data/shared/src/write.rs:1407"}
  B618["B618 program_id as_str guard"]
  E0 --> P46
  P46 -- "yes" --> B618
  P47{"instructions.is_empty() &#124;&#124; compute_unit_limit == 0<br/>crates/data/shared/src/write.rs:1462"}
  B619["B619 instructions is_empty guard"]
  E0 --> P47
  P47 -- "yes" --> B619
  P48{"intent.confirmation_nonce().is_empty()<br/>crates/data/shared/src/write.rs:2126"}
  B758["B758 intent confirmation_nonce guard"]
  E0 --> P48
  P48 -- "yes" --> B758
```

```mermaid
flowchart TD
  E0(["shared::deserialize"])
  P1{"u16::deserialize(deserializer)?<br/>crates/data/shared/src/oracle.rs:84"}
  B03["B03 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B03
  P2{"String::deserialize(deserializer)?<br/>crates/data/shared/src/shapes.rs:120"}
  B514["B514 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B514
  P3{"String::deserialize(deserializer)?<br/>crates/data/shared/src/shapes.rs:368"}
  B529["B529 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B529
```

```mermaid
flowchart TD
  E0(["shared::to_amount_spec"])
  P1{"PositionAction::Deposit(value)<br/>crates/data/shared/src/position.rs:244"}
  B45["B45 Deposit arm"]
  E0 --> P1
  P1 -- "yes" --> B45
  P2{"PositionAction::Withdraw(WithdrawAmount::Collateral(value))<br/>crates/data/shared/src/position.rs:245"}
  B46["B46 Collateral arm"]
  E0 --> P2
  P2 -- "yes" --> B46
  P3{"PositionAction::Withdraw(WithdrawAmount::All)<br/>crates/data/shared/src/position.rs:248"}
  B47["B47 All) arm"]
  E0 --> P3
  P3 -- "yes" --> B47
  P4{"PositionAction::Repay(value)<br/>crates/data/shared/src/position.rs:249"}
  B48["B48 Repay arm"]
  E0 --> P4
  P4 -- "yes" --> B48
  P5{"PositionAction::Borrow(value)<br/>crates/data/shared/src/position.rs:250"}
  B49["B49 Borrow arm"]
  E0 --> P5
  P5 -- "yes" --> B49
```

```mermaid
flowchart TD
  E0(["shared::with_scan_slot"])
  P1{"require_canonical_address(&amp;scanned_program)?<br/>crates/data/shared/src/position.rs:763"}
  B92["B92 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B92
  P2{"min_context_slot.get() == 0 &#124;&#124; scan_slot.get() == 0<br/>crates/data/shared/src/position.rs:764"}
  B93["B93 min_context_slot get guard"]
  E0 --> P2
  P2 -- "yes" --> B93
  P3{"min_context_slot.get() &lt; scan_slot.get()<br/>crates/data/shared/src/position.rs:767"}
  B94["B94 min_context_slot get guard"]
  E0 --> P3
  P3 -- "yes" --> B94
  P4{"!scan_complete<br/>crates/data/shared/src/position.rs:770"}
  B95["B95 scan_complete guard"]
  E0 --> P4
  P4 -- "yes" --> B95
  P5{"!accounts_consistent<br/>crates/data/shared/src/position.rs:773"}
  B96["B96 accounts_consistent guard"]
  E0 --> P5
  P5 -- "yes" --> B96
  P6{"scan_pages == 0<br/>crates/data/shared/src/position.rs:776"}
  B97["B97 scan_pages guard"]
  E0 --> P6
  P6 -- "yes" --> B97
  P7{"accounts_read == 0<br/>crates/data/shared/src/position.rs:779"}
  B98["B98 accounts_read guard"]
  E0 --> P7
  P7 -- "yes" --> B98
```

```mermaid
flowchart TD
  E0(["shared::deserialize_report_network"])
  P1{"String::deserialize(deserializer)?<br/>crates/data/shared/src/position.rs:4136"}
  B410["B410 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B410
  P2{"&quot;mainnet-beta&quot; &#124; &quot;mainnet_beta&quot;<br/>crates/data/shared/src/position.rs:4138"}
  B411["B411 &quot;mainnet-beta&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B411
  P3{"&quot;devnet&quot;<br/>crates/data/shared/src/position.rs:4139"}
  B412["B412 &quot;devnet&quot; arm"]
  E0 --> P3
  P3 -- "yes" --> B412
  P4{"&quot;testnet&quot;<br/>crates/data/shared/src/position.rs:4140"}
  B413["B413 &quot;testnet&quot; arm"]
  E0 --> P4
  P4 -- "yes" --> B413
  P5{"_<br/>crates/data/shared/src/position.rs:4141"}
  B414["B414 default arm"]
  E0 --> P5
  P5 -- "yes" --> B414
```

```mermaid
flowchart TD
  E0(["shared::early_refusal"])
  P1{"policy_version != PolicyVersion(POSITION_POLICY_VERSION)<br/>crates/data/shared/src/position.rs:4455"}
  B463["B463 policy_version PolicyVersion guard"]
  E0 --> P1
  P1 -- "yes" --> B463
  P2{"let (Some(wallet), Some(expected_signer)) = (&amp;wallet, &amp;expected_signer)<br/>crates/data/shared/src/position.rs:4458"}
  B464["B464 wallet expected_signer guard"]
  E0 --> P2
  P2 -- "yes" --> B464
  P3{"wallet != expected_signer<br/>crates/data/shared/src/position.rs:4459"}
  B465["B465 wallet expected_signer guard"]
  E0 --> P3
  P3 -- "yes" --> B465
  P4{"let Some(market) = &amp;market<br/>crates/data/shared/src/position.rs:4463"}
  B466["B466 market guard"]
  E0 --> P4
  P4 -- "yes" --> B466
  P5{"require_canonical_address(market)?<br/>crates/data/shared/src/position.rs:4464"}
  B467["B467 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B467
  P6{"let Some(reserve) = &amp;reserve<br/>crates/data/shared/src/position.rs:4466"}
  B468["B468 reserve guard"]
  E0 --> P6
  P6 -- "yes" --> B468
  P7{"require_canonical_address(reserve)?<br/>crates/data/shared/src/position.rs:4467"}
  B469["B469 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B469
  P8{"let Some(mint) = &amp;mint<br/>crates/data/shared/src/position.rs:4469"}
  B470["B470 mint guard"]
  E0 --> P8
  P8 -- "yes" --> B470
  P9{"require_canonical_mint(mint)?<br/>crates/data/shared/src/position.rs:4470"}
  B471["B471 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B471
  P10{"let Some(obligation) = &amp;obligation<br/>crates/data/shared/src/position.rs:4472"}
  B472["B472 obligation guard"]
  E0 --> P10
  P10 -- "yes" --> B472
  P11{"require_canonical_address(obligation)?<br/>crates/data/shared/src/position.rs:4473"}
  B473["B473 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B473
  P12{"let Some(action) = action<br/>crates/data/shared/src/position.rs:4475"}
  B474["B474 action guard"]
  E0 --> P12
  P12 -- "yes" --> B474
  P13{"action.command() != command<br/>crates/data/shared/src/position.rs:4476"}
  B475["B475 action command guard"]
  E0 --> P13
  P13 -- "yes" --> B475
  P14{"let Some(next_action) = &amp;next_action<br/>crates/data/shared/src/position.rs:4480"}
  B476["B476 next_action guard"]
  E0 --> P14
  P14 -- "yes" --> B476
  P15{"next_action.is_empty()<br/>crates/data/shared/src/position.rs:4481"}
  B477["B477 next_action is_empty guard"]
  E0 --> P15
  P15 -- "yes" --> B477
  P16{"!essential_missing<br/>crates/data/shared/src/position.rs:4491"}
  B478["B478 essential_missing guard"]
  E0 --> P16
  P16 -- "yes" --> B478
  P17{"wallet.is_none()<br/>crates/data/shared/src/position.rs:4497"}
  B479["B479 wallet is_none guard"]
  E0 --> P17
  P17 -- "yes" --> B479
  P18{"expected_signer.is_none()<br/>crates/data/shared/src/position.rs:4500"}
  B480["B480 expected_signer is_none guard"]
  E0 --> P18
  P18 -- "yes" --> B480
  P19{"market.is_none()<br/>crates/data/shared/src/position.rs:4503"}
  B481["B481 market is_none guard"]
  E0 --> P19
  P19 -- "yes" --> B481
  P20{"obligation.is_none()<br/>crates/data/shared/src/position.rs:4506"}
  B482["B482 obligation is_none guard"]
  E0 --> P20
  P20 -- "yes" --> B482
  P21{"action.is_none()<br/>crates/data/shared/src/position.rs:4509"}
  B483["B483 action is_none guard"]
  E0 --> P21
  P21 -- "yes" --> B483
  P22{"reserve.is_none()<br/>crates/data/shared/src/position.rs:4513"}
  B484["B484 reserve is_none guard"]
  E0 --> P22
  P22 -- "yes" --> B484
  P23{"mint.is_none()<br/>crates/data/shared/src/position.rs:4516"}
  B485["B485 mint is_none guard"]
  E0 --> P23
  P23 -- "yes" --> B485
  P24{"next_action.is_none()<br/>crates/data/shared/src/position.rs:4528"}
  B486["B486 next_action is_none guard"]
  E0 --> P24
  P24 -- "yes" --> B486
  P25{"entry.field().is_empty() &#124;&#124; entry.reason().is_empty()<br/>crates/data/shared/src/position.rs:4533"}
  B487["B487 entry field guard"]
  E0 --> P25
  P25 -- "yes" --> B487
  P26{"!EARLY_REFUSAL_REASON_FIELDS.contains(&amp;entry.field())<br/>crates/data/shared/src/position.rs:4536"}
  B488["B488 EARLY_REFUSAL_REASON_FIELDS contains gu…"]
  E0 --> P26
  P26 -- "yes" --> B488
  P27{"!provided_reasons.insert(entry.field())<br/>crates/data/shared/src/position.rs:4539"}
  B489["B489 provided_reasons insert guard"]
  E0 --> P27
  P27 -- "yes" --> B489
  P28{"provided_reasons != expected_reasons<br/>crates/data/shared/src/position.rs:4543"}
  B490["B490 provided_reasons expected_reasons guard"]
  E0 --> P28
  P28 -- "yes" --> B490
  P29{"Some(action)<br/>crates/data/shared/src/position.rs:4549"}
  B491["B491 Some arm"]
  E0 --> P29
  P29 -- "yes" --> B491
  P30{"PositionAmount::from_action(action)?<br/>crates/data/shared/src/position.rs:4549"}
  B492["B492 propagate error"]
  E0 --> P30
  P30 -- "yes" --> B492
  P31{"None<br/>crates/data/shared/src/position.rs:4550"}
  B493["B493 None arm"]
  E0 --> P31
  P31 -- "yes" --> B493
```

```mermaid
flowchart TD
  E0(["shared::parse"])
  P1{"input.is_empty() &#124;&#124; input.chars().any(&#124;c&#124; c.is_whitespace())<br/>crates/data/shared/src/shapes.rs:50"}
  B509["B509 is_empty chars guard"]
  E0 --> P1
  P1 -- "yes" --> B509
  P2{"input.chars().any( &#124;c&#124; !matches!(c, '1'..='9' &#124; 'A'..='H' &#124; 'J'..='N' &#124; 'P'..='Z' &#124; 'a'..='k' &#124; 'm'..='z'), )<br/>crates/data/shared/src/shapes.rs:55"}
  B510["B510 chars any guard"]
  E0 --> P2
  P2 -- "yes" --> B510
  P3{"bs58::decode(input) .into_vec() .map_err(&#124;_&#124; AddressError::InvalidPublicAddress)?<br/>crates/data/shared/src/shapes.rs:60"}
  B511["B511 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B511
  P4{"decoded .try_into() .map_err(&#124;_&#124; AddressError::InvalidPublicAddress)?<br/>crates/data/shared/src/shapes.rs:63"}
  B512["B512 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B512
  P5{"canonical != input<br/>crates/data/shared/src/shapes.rs:67"}
  B513["B513 canonical guard"]
  E0 --> P5
  P5 -- "yes" --> B513
  P6{"is_exact_decimal(&amp;text)<br/>crates/data/shared/src/shapes.rs:318"}
  B522["B522 is_exact_decimal text guard"]
  E0 --> P6
  P6 -- "yes" --> B522
  P7{"!(is_exact_decimal(&amp;text))<br/>crates/data/shared/src/shapes.rs:320"}
  B523["B523 fallback branch"]
  E0 --> P7
  P7 -- "yes" --> B523
  P8{"input.is_empty() &#124;&#124; input.chars().any(&#124;c&#124; !matches!(c, '1'..='9' &#124; 'A'..='H' &#124; 'J'..='N' &#124; 'P'..='Z' &#124; 'a'..='k' &#124; 'm'..='z'))<br/>crates/data/shared/src/write.rs:754"}
  B583["B583 is_empty chars guard"]
  E0 --> P8
  P8 -- "yes" --> B583
  P9{"bs58::decode(input) .into_vec() .map_err(&#124;_&#124; invalid(&quot;invalid signer public key&quot;))?<br/>crates/data/shared/src/write.rs:759"}
  B584["B584 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B584
  P10{"decoded .try_into() .map_err(&#124;_&#124; invalid(&quot;invalid signer public key&quot;))?<br/>crates/data/shared/src/write.rs:762"}
  B585["B585 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B585
  P11{"canonical != input<br/>crates/data/shared/src/write.rs:766"}
  B586["B586 canonical guard"]
  E0 --> P11
  P11 -- "yes" --> B586
  P12{"input.is_empty() &#124;&#124; input.len() &gt; 107 &#124;&#124; !input.starts_with('/') &#124;&#124; input.contains('\0') &#124;&#124; input.chars().any(char::is_whitespace)<br/>crates/data/shared/src/write.rs:831"}
  B588["B588 is_empty len guard"]
  E0 --> P12
  P12 -- "yes" --> B588
```

```mermaid
flowchart TD
  E0(["shared::as_str"])
  P1{"Network::MainnetBeta<br/>crates/data/shared/src/shapes.rs:140"}
  B515["B515 MainnetBeta arm"]
  E0 --> P1
  P1 -- "yes" --> B515
  P2{"Network::Devnet<br/>crates/data/shared/src/shapes.rs:141"}
  B516["B516 Devnet arm"]
  E0 --> P2
  P2 -- "yes" --> B516
  P3{"Network::Testnet<br/>crates/data/shared/src/shapes.rs:142"}
  B517["B517 Testnet arm"]
  E0 --> P3
  P3 -- "yes" --> B517
  P4{"PortfolioSection::Lending<br/>crates/data/shared/src/shapes.rs:532"}
  B532["B532 Lending arm"]
  E0 --> P4
  P4 -- "yes" --> B532
  P5{"PortfolioSection::Multiply<br/>crates/data/shared/src/shapes.rs:533"}
  B533["B533 Multiply arm"]
  E0 --> P5
  P5 -- "yes" --> B533
  P6{"PortfolioSection::Leverage<br/>crates/data/shared/src/shapes.rs:534"}
  B534["B534 Leverage arm"]
  E0 --> P6
  P6 -- "yes" --> B534
  P7{"PortfolioSection::Earn<br/>crates/data/shared/src/shapes.rs:535"}
  B535["B535 Earn arm"]
  E0 --> P7
  P7 -- "yes" --> B535
  P8{"PortfolioSection::PrivateCredit<br/>crates/data/shared/src/shapes.rs:536"}
  B536["B536 PrivateCredit arm"]
  E0 --> P8
  P8 -- "yes" --> B536
  P9{"PortfolioSection::Liquidity<br/>crates/data/shared/src/shapes.rs:537"}
  B537["B537 Liquidity arm"]
  E0 --> P9
  P9 -- "yes" --> B537
  P10{"PortfolioSection::Staking<br/>crates/data/shared/src/shapes.rs:538"}
  B538["B538 Staking arm"]
  E0 --> P10
  P10 -- "yes" --> B538
  P11{"PortfolioSection::WithdrawTickets<br/>crates/data/shared/src/shapes.rs:539"}
  B539["B539 WithdrawTickets arm"]
  E0 --> P11
  P11 -- "yes" --> B539
  P12{"Direction::Deposit<br/>crates/data/shared/src/shapes.rs:581"}
  B540["B540 Deposit arm"]
  E0 --> P12
  P12 -- "yes" --> B540
  P13{"Direction::Borrow<br/>crates/data/shared/src/shapes.rs:582"}
  B541["B541 Borrow arm"]
  E0 --> P13
  P13 -- "yes" --> B541
  P14{"Direction::Share<br/>crates/data/shared/src/shapes.rs:583"}
  B542["B542 Share arm"]
  E0 --> P14
  P14 -- "yes" --> B542
  P15{"Direction::TokenA<br/>crates/data/shared/src/shapes.rs:584"}
  B543["B543 TokenA arm"]
  E0 --> P15
  P15 -- "yes" --> B543
  P16{"Direction::TokenB<br/>crates/data/shared/src/shapes.rs:585"}
  B544["B544 TokenB arm"]
  E0 --> P16
  P16 -- "yes" --> B544
  P17{"Direction::Staked<br/>crates/data/shared/src/shapes.rs:586"}
  B545["B545 Staked arm"]
  E0 --> P17
  P17 -- "yes" --> B545
  P18{"Direction::Unstaked<br/>crates/data/shared/src/shapes.rs:587"}
  B546["B546 Unstaked arm"]
  E0 --> P18
  P18 -- "yes" --> B546
  P19{"Direction::Reward<br/>crates/data/shared/src/shapes.rs:588"}
  B547["B547 Reward arm"]
  E0 --> P19
  P19 -- "yes" --> B547
  P20{"Direction::Ticket<br/>crates/data/shared/src/shapes.rs:589"}
  B548["B548 Ticket arm"]
  E0 --> P20
  P20 -- "yes" --> B548
  P21{"SignatureScheme::Ed25519<br/>crates/data/shared/src/signer.rs:55"}
  B549["B549 Ed25519 arm"]
  E0 --> P21
  P21 -- "yes" --> B549
  P22{"SignerProvider::OpenSsl<br/>crates/data/shared/src/signer.rs:75"}
  B550["B550 OpenSsl arm"]
  E0 --> P22
  P22 -- "yes" --> B550
  P23{"SignerProvider::Hardware<br/>crates/data/shared/src/signer.rs:76"}
  B551["B551 Hardware arm"]
  E0 --> P23
  P23 -- "yes" --> B551
```

```mermaid
flowchart TD
  E0(["shared::from_str"])
  P1{"&quot;mainnet-beta&quot;<br/>crates/data/shared/src/shapes.rs:158"}
  B518["B518 &quot;mainnet-beta&quot; arm"]
  E0 --> P1
  P1 -- "yes" --> B518
  P2{"&quot;devnet&quot;<br/>crates/data/shared/src/shapes.rs:159"}
  B519["B519 &quot;devnet&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B519
  P3{"&quot;testnet&quot;<br/>crates/data/shared/src/shapes.rs:160"}
  B520["B520 &quot;testnet&quot; arm"]
  E0 --> P3
  P3 -- "yes" --> B520
  P4{"_<br/>crates/data/shared/src/shapes.rs:161"}
  B521["B521 default arm"]
  E0 --> P4
  P4 -- "yes" --> B521
```

```mermaid
flowchart TD
  E0(["shared::is_exact_decimal"])
  P1{"body.is_empty()<br/>crates/data/shared/src/shapes.rs:335"}
  B524["B524 body is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B524
  P2{"parts.next().is_some()<br/>crates/data/shared/src/shapes.rs:341"}
  B525["B525 parts next guard"]
  E0 --> P2
  P2 -- "yes" --> B525
  P3{"!digits_only(integer)<br/>crates/data/shared/src/shapes.rs:345"}
  B526["B526 digits_only integer guard"]
  E0 --> P3
  P3 -- "yes" --> B526
  P4{"None<br/>crates/data/shared/src/shapes.rs:349"}
  B527["B527 None arm"]
  E0 --> P4
  P4 -- "yes" --> B527
  P5{"Some(frac)<br/>crates/data/shared/src/shapes.rs:350"}
  B528["B528 Some arm"]
  E0 --> P5
  P5 -- "yes" --> B528
```

```mermaid
flowchart TD
  E0(["shared::wallet"])
  P1{"BindingState::Bound(wallet)<br/>crates/data/shared/src/shapes.rs:468"}
  B530["B530 Bound arm"]
  E0 --> P1
  P1 -- "yes" --> B530
  P2{"BindingState::Unbound &#124; BindingState::Cleared<br/>crates/data/shared/src/shapes.rs:469"}
  B531["B531 Cleared arm"]
  E0 --> P2
  P2 -- "yes" --> B531
```

<!-- retired: B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B385, B386, B387, B388, B389, B390, B391, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B415, B416, B417, B418, B419, B420, B421, B422, B423, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433, B434, B435, B436, B437, B438, B439, B440, B441, B442, B443, B444, B445, B446, B447, B448, B449, B450, B451, B452, B453, B454, B455, B456, B457, B458, B459, B460, B461, B462, B494, B495, B496, B497, B498, B499, B500, B501, B502, B503, B504, B505, B506, B507, B508, B557, B558, B559, B560, B561, B562, B563, B564, B565, B566, B567, B568, B569, B570, B571, B572, B574, B575, B576, B577, B578, B579, B587, B589, B596, B597, B598, B599, B601, B602, B603, B604, B605, B607, B608, B609, B610, B611, B612, B613, B614, B615, B616, B620, B621, B622, B623, B624, B625, B626, B627, B628, B629, B630, B631, B632, B633, B634, B635, B636, B637, B638, B639, B640, B641, B642, B643, B644, B645, B646, B647, B648, B649, B650, B651, B652, B653, B654, B655, B656, B657, B658, B659, B660, B661, B662, B663, B664, B665, B666, B667, B668, B669, B670, B671, B672, B673, B674, B675, B676, B677, B678, B679, B680, B681, B682, B683, B684, B685, B686, B687, B688, B689, B690, B691, B692, B693, B694, B695, B696, B697, B698, B699, B700, B701, B702, B703, B704, B705, B706, B707, B708, B709, B710, B711, B712, B713, B714, B715, B716, B717, B718, B719, B720, B721, B722, B723, B724, B725, B726, B727, B728, B729, B730, B731, B732, B733, B734, B735, B736, B737, B738, B739, B740, B741, B742, B743, B744, B745, B746, B747, B748, B749, B750, B751, B752, B753, B754, B755, B756, B757, B759, B760, B761, B762, B763, B764, B765, B766, B767, B768, B769, B770 -->

<!-- branch-map: {"version":1,"mode":"10487f53422c0313df486729","ignored":["00175d852dcf4a3cacf65065","0035efa2fa1b57605488c87d","003977361ae1a2193e4e29dc","01cc5989b0fd92aa79c715da","01f5b88d099575704cd2015e","01fb1e19c68030321b825ecf","021ae896665fc75c92795482","03449d43496f954368901f26","04577453e1e8c79a270a1e56","0493e6d951113f825b6dc2e6","052e8fb00e9dade70a4b952a","053d55a311b24c3943ff139a","0563e26331392f1d0dfe15c6","05a9bbafeb48c0b351ff917e","05f9c5b95fe7fdb99b7c9f63","06575db70733ce27d3d2c951","072477811740c80a50188749","07263736cb4632402d7485f4","07675499a51239b0e41d0be4","07c5039d786e2a65c016907f","07d67ef010e84eb3ba3c8d97","0814fce402411223e016c888","081ae842186e81090d2688a3","083854553168d217efbf2df1","08603a9f5f2d176be48dea03","0869f6f4cba14a9233e9e094","08ca57efa388dd8b2b97fdc1","08e20e6fa697df370c26cffa","097cc89f78213a4417ff8285","0a01475c2c94835627e90231","0b70decde19f23674531c2d2","0bdb4d23f1b71d5b90a75130","0bf4c27a155b208fc15974c8","0c32b8e967904b4bbc9db57f","0d03e3c6ef4fb28850e05542","0e232817e75846ade1b3fcac","0e42dca46359096aa7358db9","0f0c489c065d914f47a1e41d","10a72192eb6419c2c5053434","10d908e054b5532a5ca8f45f","10e3f8f6b083db26bb406d45","10eafd383e0c5a1dd9317e56","117ef38d58c0eec59ebd71ce","11edf813f3c8aab8abc89f93","1217c7a179fab66d4f0121ba","124d0b02255098353baa7212","12c93617a405a817700df3d2","12cdedc3f2948a29b9b2b0b7","12e3d5786e9bf3916dc1abac","12f80f24fffbd2d16f4e6ef7","1327bd38f7cbf756a4fed8bf","1338b165039e744de4bf1b87","1343ac6f61e5edf5d6d1842d","13630dcd4c4c99296e87960e","13c70b8a7f7c184e59ed4fc3","13f61c979b54a98e8c0215c4","14df6a14b88f11be329440a8","154cf1f2107bb28b1cfaf2a8","15648e33569d177a65027b2e","15a8fecab46e83ec02a1281e","15d004a8e50a391f6adcb7ed","15d927bc2f22b679d2a5479f","15df9f44f9ede6d06a18cd32","160871c99004cab3feda768a","1615cddfa9b2517003e9a87c","16b55b5c1eb88d26d03d6f70","1738d3156f2db9cb9b40d33d","18106974fe7ca3e9d8922825","181d1c2e0777a65d5dd97fc8","182684f5bacd568fc2021c18","184e6d2f4117d60f81aa86f4","185df0313a5fba837e4e0800","18894a8b9bc5c0765a6a4a1e","18c4d09c739d73889ac1d846","18e77db841469c61040c7675","190bab1c7ee799d01ce17c1a","1946c9dfa9e2d5e9d2a34470","1a0e7c1de96f1df1edd2c140","1ab517de8a53306f629adfca","1b2fee186bcf63e2f96973b5","1c75deb24772c079720c4ba3","1cb2478fc4900741ad994d47","1cb9ed1040ad8e3a9f9d605b","1ccf9b8419517562d143d6a5","1d00aa985b710593aa64a204","1d399f91cde016355cf971a7","1ddca19c3e7bcceef3f4a190","1ec57b366375d006cde963dc","1ef407f03beb62be2a662438","1fece3c31738cdbfc29a62fb","1ff3a34536c4ea679431b4b2","20718f9f92a4673f60ff0e08","2083d4bcc282aa49cc6b5d99","20979af9af706fcfe78d169d","209b12a51214bd507a523da3","20e14322258a48e6882b6727","20f02ee6537f2e7560d2b3a4","20fc96196a5678619fe785cb","210e4b845cb6580563fa302d","211660f32cad3bac5308ea16","21cc8f734f5ba3a04ee634ed","23077f1980bb408741848f05","23850fb809823a9f463e6a68","23f9251cdb752c69261bf02c","249af0cb43db8fae4488643c","24fc8525b65674d23100ed21","2518369fa61c347e3b2b01a9","251a72876c59d9a734cfe2c0","258c568389fc771b890771c3","259643c7e23307e5111fb0bd","261d05adc225f660bb28f7ed","2670dcfb5cc093ffa829b735","2679ffb6c661b1e739cdca0e","2888f0aefe6648a69ab36445","29b6f8af4d921d94b0015498","2a0af07716f42f7df5d73a01","2af1f061bf9aa771c25d576d","2b710fd46da93bfbaecacbfa","2b98e1b14d807f78d2539063","2c09a4767b0773ca848f205a","2c2ee1dffa3e26711f30c4c5","2c64317b608ab4695559e3d4","2c8a5b5dda0cfae7d5d72070","2cfc8ebfdae8eea06d9bbd20","2d1c6c06c31dd311a28af82a","2e27dc34ba495bdb19dc1d93","2ed6deb4001f17508cf24708","2ef513a8f4129a9e5fbe156a","2f031524003126532cc496d1","2f0738cffc512a13fbd15841","2f20045f5442b629f52c579d","2f86b35fce427a86a0a0c1aa","3062ec254358f6b0442ace36","30a224a8369e4a6b0653e49a","30b80c05dc5d5cd5517d37d5","330281f285b34739b8aa4ed0","33633b89f97916e0957a5985","34b745c87fb7cd358d5729e9","34c09c8860cdb541f70712f4","34e9e8d0d10c58e53ad26251","3555ff233eb9ffb73678dc83","35a017680c56d74a3da654d7","35a0ddd95d81d0f4bd384bb3","3658389a11a533be8d67c785","377b75d110bd3159e5d136e2","38047520347fbb36091f447f","3905e7cee0d97d71c7567092","393625f9c92ce88e7d1d2b89","3a08bcfe9c7cff1bd726a75b","3a1e4547af7c9cc220e9214c","3a38760b42596e6b6ecc0815","3a562b9ba6501fd0dd22cbf2","3af555cf59b351218434b8c3","3bd274660049bfa396eefa1b","3bdcc037dc44a75991f066a4","3bf9154b758e6ff98beed70e","3c090ed73fbcc388a8121478","3c76bab2863fbc31a4390259","3ce6a388f7de3bb04b6605d5","3d80ea2f84c3a192f2a011ba","3dd85c77aaf26c40e6d3e88c","3e9046834488a8a64de2f0f4","3f4d1361ea5b07565d9b3e92","3fb121db347f5c303fc73972","3fff70249eeca2408de0fe8a","40356533b704e688a092b4be","4056926922099ec75f7c6bd4","407e6e6f18954b0f56615976","40942722111f2694dfab1bcc","40f9fc5582d685845c144311","422cdba5aca73e08eea97a6c","424bc61a6f7205dc7268099e","42dfff0dd7617bce2bcf5e13","4413fe01f96f65aa666f0755","44268ddccf20ed365651a1fa","446546cc40c714c10c827c55","44703fa5068fc39c5f44b1a6","44c8e96ff87ab2ee282522d7","456aa1e673afa9362aa43874","45865f8eb2c3575d5155b474","45b055972e279399580f1009","45d23af56a5623537d7763cd","464375878dc007c34c028c3e","46ed801af10535c2855f7a91","47cdd698bfea98933e54932f","48404f16059c0137a59c7158","494afbe3ee9a57c372b2468a","49fbd820ed08e3d19b46df65","4a3b6f17fc13b91ebc9de9f0","4b334af17c95094131d870c6","4ba0c11ea118e92dab64df2c","4ba522fb895b12631a27d711","4c3a4f07fc01ef52ac9e0040","4ce04ee5657dc2f1bce01249","4d102ddad3c7a22b3f8dbc88","4e04dacd20d1a7d0952dcfc5","4f418312cfb65a18e105ffa3","502fd3a0ed6d2ce1185c8506","5091f0edbb9e7a46588706dc","50b815f159e8028013f7ff1f","518f449063c93001cb10b444","51cd7880f8810887e963476f","51d7cfa497a1ee40cb63be9d","52a95a20b9b955022fe43ec8","5339b3895ffa9929463da702","53507dc033dd0eebdde179b5","55267d9b0a7344df26047865","55626ddd0346085ea81bc44c","558d85e24f1a76714145b535","55dec201c5bfcd5095b02ae8","561891492b164cd9a6974a15","562324daaa86434f8b5c435a","5665defaa42fbeaa32b269fc","56c4e5035063ce55b69e1842","56fff89249299b9e80461d9c","571fd1d2254f1631ea4aaf73","576a07f5bea25a9a9548ac7e","579f9b9ea8a25b5eba6af788","57a896b4043b6133960dd8f3","57e585c0221d1eb56a2ce735","58a51648e8cd2ec9c67664cf","592e9995e21669a23ea73da9","59a1b54cf230bdfae74ce9a5","5a9121550e493f6115e9f376","5aeb726824692e60ad8561c7","5c1691e4d6a4e7189490fa42","5c448cb2934a36242051b844","5c7a974da2d1459705a019c6","5cc44e96bd814958d855f283","5e04f7dbc58488ac1f05c689","5ecd575a519f147aa2d1ea9c","5f25f03c2a621be4564f61aa","5f75959c54da5629c659149a","6040700a0692755c157efcdf","61a5e5373014309fb4198bae","61b8eced01534465bd06f2c2","623a161d659c84b321deeb6c","624a9235a2d214a7d3c9af6e","6325bd5ad19f674a477ba8a1","633e87b702e58de6b4edbd38","6477ae9cb5e4f722cdc5c2ed","64b85bae383757eb040a6720","64cbd386ea4ede3d79e76155","64d7b3e95f6e63a4a9721d0e","64e22e871484498b490bf853","650e652f8e13701349e9b221","65891c7a64c5f25da74050b9","65bf75296451709eb3b83993","65c053fba32a51a502e31920","65ef144b53687f527e8bd7fb","664501e3b1bdccb99203c0e0","66545113234f0a73c93a034c","671212ea1ccb382ffa2b4eed","671a33aea6af4c7c6b1891eb","68ebac471c29a7d70c6cd502","6930e84d6b05ada92425db22","698eb4df860f1d32733de804","699ce0b48c95eeae2742e1a9","69a2f82063f3a133343cf49e","69c45f94170b69e851e3098e","6a65c02bbe3a3cca8f798a54","6adf0ac69781dc901c4001a4","6b0b120afb5a7f5bcfec390f","6bde4d9cd4f37a7b63868aa0","6cd50370b55995a49609f50a","6d2e14722255e1b7cc6a17d4","6d6360f42a5ac9c4ecd0d51e","6daefde7da06403c3c8c9677","6e17001d45af86f3124e81da","6e2a16f51342c20063583e51","6e51fc41f7e5b84f5f267df6","6e521db3a711729f6da1572c","6f1d2733511449334e00ea8a","6f423be40693385ed1c8bd2b","7070ec1d4e28381909cda455","70d34a769a3d61ed1a2e8046","70d91384aa3cdf20c36a8a7c","712dd287d2bff4d6667b036e","7176c5b3b19d71c36269052a","71a855ab21a96945ef3fc287","720f18e3050f90dd9b0d51da","72c3e155a92c16477a581f3d","7313177eac63ba2d2dd5ccc7","732059e41426b8cd920de095","73bd52b4866e98fc0305c275","743147365a705178ac71fbc9","744d6b88a1e4e6f4f4883b02","7491db5dc91eed619fc277dd","74f2b20380932ddd554bf22f","7540cd8536c6fb21e4846f74","7579d16630647464fa20f4ea","75891a33aa58bb771c8731ea","764e42ddf32ea6302f5327e5","76aeb4690be9e0231710405b","76cecd2692cd8d3b79630bdb","76f8b05e2308962a9f1eddb5","785f406c897c49aefcc80097","786e7c42c5b34238b28fb98d","79257dd039b40d4d381c0cb6","7951eef765d0754a059340fd","7abdcb7cf6f0922fe427c0b9","7ae5dfeab2ef5c4f1e5c4cad","7b202844a71f55d3644f9023","7c0aae27cf7ed1912d03a84e","7c57624af742874dce33ca53","7c9cb264ac013daedc72c9fe","7ca206aebae30c6ac5c50d4a","7d2d6c96c433a002ee2c4298","7d94e7ef92dbf03437e3ebc2","7ddec33c1eb4d5dd0eb0d10e","7dea1d4c11a14d05a22a6ca4","7def0b0618c453c6a50f1ca8","7df5de6941e50e09ad4123bc","7e0b90d169caa75df4b5ee01","7e55fdd9ae6e50a1b65c653c","7e6e8a7ead6d6af69134752e","7e812626099f6e7794b2a027","7eb06ed47fb92f27ebd52ebb","7ecc8ffc496e6498848dab08","7edb1a5d6a235593dfa13646","7f57fb74cdbfacf7ca1f0f77","7f5d95b388897f8ea60ae038","7f7d8503038845f99d5199c0","7f9e8a06d59405d1c9b7ed2b","8031e6318ad581457b27a8a5","803a0b0b3f18b5b632374f32","80e997603141b8070a574ffe","81eeab8798add828801e28b7","821cddf48a2a425dc3fc438f","825ba6263d9b6df30ce8a80c","83300e3ad6e6e5f11cf78902","840e96b10b57ba0662aaa0d8","8481db70f22e9729f9654948","84a36a23ecad63b959f85aae","84a38eecac74936ca9d28910","855d2272ea1a8942a7c976c4","8745b5b99bbdb07792e97bdc","87a0bdecab374c70643ec6f8","8802167c6612c6d3f6864875","88c40ee1ca88ada80b7b73ef","88d93f1b282ceb0e75fd5c3d","890994c092a72ab81623fd5b","89ab67ba83d8cfbafcff6daa","8a35d3e86fa3fb16c6aabb5e","8aa5e38940e1e839e11ba6ac","8ae57e6db14b89c9f3ad2db2","8b42d20ee234a08cacda06c7","8bcc23ff6a774867667c2aa9","8d5ee8c4969fecc807cbc4cd","8d95d52ce19755612ec73dee","8dab279d0f080f1d772c12c1","8e0757bcc7010b888d8721f1","8e08e9e49ba7d176457a99ca","8e772eaa693f1494232f8344","8eff5ba64e7cd00c3e0274d3","8f1b626480e82397a29ae9eb","90005af065fe18aab8b9b0ff","90aef2bb754e13e859d51c79","9147fefe85901a9b2cc12a2e","9176fd730f93658c57822f45","919da8fa67c0958b54f6bb05","91d4ffb4d283cc304337bb0b","921057f338cfda134d704745","925e63a4a5dd8d8c12ee5a8e","92b00b68b45da6e80821cabc","92da205ec8f24fa8e3b698da","93a6474a06b13f9220a1dd8d","93e72f112fe22c183bba2bcf","940786f67d67ac363437e9cf","95b7bdaebac1cffcf27ef84b","95d792704d9754d89aff7d23","95fdc0f86d055e897540b01a","96c86381a3a9c17e18f451f9","96fab36ff9d64c9f8c4cc66b","97972d16ee9021d589f9ed4f","97fee67a948639e0d0aab612","982e9474ac8967dd173b55aa","98552c9e3e21520069c3fba9","993f380cb4bef6e29b07a310","9a5c6a5eb31a8bcb1ef84e6e","9aef4946998c78c86c645090","9bb61ce9e4be906eca140aec","9bf5d4b6345378ec090f0d29","9c03755332ab0236f46f592e","9d35b6faa5eb468f6de7ed69","9d413589f0cc133830d18f38","9dddac3a4baf505400ec5902","9e89ccc464e8f82c839db550","9ebe7eceb19fe7df6a418333","9ec2eaa050ead61037ca25a1","a04232da2636c85fcf0df62e","a0d5245b9ded25347c49d8c9","a0e649103420faed41ff3791","a149be915ab5dda666f854b9","a1dcc0fd91e25925f7fba217","a2acb48443ea8750217e5238","a2e9f27a477e3736ad1f2a41","a2eaecd60ebb62c3cb993bc9","a2f5c8a0a80d40dfc3238550","a3f0aab93dd7ba8f40dd8386","a444bfa5f79d0f851d9d83a1","a4c17b6bef78a6eb891536de","a54d92f718e8593fc11c92ff","a6e83e591330ef63e2ede525","a75e428245b3f514af072ef7","a7f417d9402b68e8774e4a2a","a81d5167ac42495989381011","a829dc44015aa1d820126f93","a8ce67f75f5694b4c67c1941","a9133d9a46c9432c109e0f7b","a98bdf16f70f16511a7e9f8d","a98d9cfa419d37e63d2d7801","a9bab2f599ee6184c796b47e","a9c4635f4949a4d89c769452","ab23cc8aac9e73e32b49a6f3","ab2cc12df798b52e6e1224e1","ab7643eaab8d770325972d65","ab80285ed4ac27cea0d6f8e2","ab82a39d1ad2487cce5f22e7","ac292c156b324bf6d7fc2565","ac5d40524ce33d3f04f8774b","ac822ca2383e74d59467c7e5","ac9270b08e2bb86d9f3a9283","ace300270c2830d4a164cc77","ad2d71cec94dc77d4eede150","ad2e31224b0105c95e985d4f","ad6d20a0b37fb9e6941a0532","ad89bda52ac0056a725c6880","adae16c364e44f1b96584b76","adae5e852577ead8f0b554a3","adc35af66b06ccfeccefce62","ae7c450b979c451611c9b465","aec7ffe9ec9cd9ca5e50eb86","aee3b1ea15cedf5d8527d97c","b03e36dd9cb4daf19965086f","b06772bbb5d551397ad94ec2","b13128fe3f35f64a48db8b0a","b2634f9e7f1a188395fed2f5","b2cede5be9aa21f329d778c1","b3589b3cbe4da5e7d2d57395","b35d34799f27daed5a32783d","b3d95b74ef40c986cd033fd9","b4648bc45de75ae37242ce7e","b46ffa928733c84375538bbf","b4c42ea738e5c156939396b1","b4debbd526128019ab343dc4","b565cb2973dee76dd093d790","b5f4b447a303513a5b42f8a7","b5f59097476e5a2e60304dfc","b65f21c344486eecebc99397","b66d5c7680221e77ab09bbfa","b756acb15bfed5e5946174b7","b77d557e3511a21d05989a23","b80d8839b6249d8655db30c3","b85c74172ae16aa1b1724ae2","b9abdd262cd4fda33a193c79","b9ddc94b60ab9b7266cc9d1e","b9de56666c66a727d5a7ee56","bb34ca9f5e11cfe11cae30fa","bb8852af2ce1c4a9f51116c4","bc1c1adcd881d58dffe294e8","bca97a16db9318b356751d6b","bcd315af27e46d9aa323112f","bcd4aba39d2a4ddd0cd920f7","bce2675b32212d5f49eca769","bcf83887700a081e8acb574f","bd2e775171284371cb02018d","bd34cac51828c34cfffc0243","bdba1d5c5cd81e7c44e01404","be86533e03544143fc3c8618","be9138ffb0e396652a19e06f","beb808d8a1015689a1b53669","c0ff951ec9817f4069e24d3e","c146129fe0eb93b51af3bf0c","c1c583c0fe95e470bc8ffb15","c1f3aa57f3892f1c405c9398","c21570e9d7f55b5d8b56eb2b","c251676d7bdcf6cc07bba04e","c26d1cbf0e788615a07cce36","c30d0468c1699bd769da4507","c4288b79ab28325a50409c4b","c4afc60201b37e6faaee1e9f","c55dbbd35730b1bd20fbb4b1","c5847145872a0670d3e895ce","c59262cfbc7b197407201ca9","c5c822c9af26e6a9d8152329","c5e153a094bbf0522f32c8f6","c61d844528581a1df0e49270","c62dece49d329b09ad2d0132","c64460dc752eae7e528144d0","c6d7ba70ee4845ab9a8d2003","c7c097ccd603288c2b47212c","c9381734fb5e6d5e9f7f7876","c96e1ab2a63422b0fc4d167e","c9d13cff23b12fc953587ddf","ca08148d5b95f3f514079a03","ca1a86232527b1e4dc11bb75","cabe6bdbe134394430289103","cb1227508ad7f9d76446de8c","cb5da88bf8b099e0ce18ede0","cc46f961cc2d7eb0628b6e08","cc96c791016d647483d78bbd","ce5f445c6e2e5429585be845","ce7e5e76e0dd6e0ff5fe67fc","ce95656f7594cfc944fe6fa8","cedc99b190cde580ad0dc295","cf1bea06f68189879e19556e","cfd9d51793cbb8ab955e4947","cfdc6f5da94e04e3356b22ef","cfdfb906d4de898048752377","cffd3930dddc2f452e98d298","d02af7698fda81140275a77c","d07837bb2b6ecb0b580d8cc6","d0f477757eeae5b25aaa1182","d14c40f66a4e7d5565ccdfc5","d164486895f12b7dedb4f24e","d1ac5d40a34b54208d63dc52","d232f0594ab14a2dfc75c595","d23341149e62dc4949f23d6b","d2e3cffa0f388306a8d83f64","d37efef612a341f03b53bdf1","d3cb7521076572bd43b6194a","d40bab460ecf4382a5dcc768","d596c4a3fc2e856213b932f8","d8096a9b665a63fd4cb41615","d86fbcd0784761bd9906c523","d8d9c4a05a1faf8ce614901c","da822ab87a95c435f6514f0a","da83e0ca74b709cceb4d1f68","dade9aef9dc9e8fbe22ac6ac","dafb30d08b7f60af6de87be9","db50c7335164554f9ac505db","db803ed75abf40019e833c8c","dbcae30426e9297036e7cc78","dbe83c337cd8c227a986b508","dc3ea4626282ea6e38123bc6","dc54d98a9a409b529f9ba692","dcc2b9298ac274aba8392810","dd6384355e0ecc91e29b403c","dda38c6824e1c721715a2480","ddae91fae0e26d49fd541a08","ddc02814fac2eb50ed121599","de56ff35392b14239396de17","dec6a08f1d7b246c8c70e1d1","df7abd874c4dff5b2f39851c","dfb314a3f72ca3427d1921e6","e07652aad7edfb577241dc43","e0d00bf167f89d764c9a7fb7","e15e9c869f7079d32c7af682","e18d8924fdba2e1106d18322","e249e9d5e68b02c01d1cfcc2","e265e3d15179508dae505a16","e3309166c744b8c8673e33d2","e3742175eca9bb4956de6f29","e3a16c344d2f4eb3d9a5325d","e3c5752850bef798bcfd0959","e3d3d326bc204f7493e30a3a","e442a63a861ade29d1b9fe69","e463f33dd0e95e338a8dd237","e4743441fedb5740e2b441dc","e4851f83bd61de4658ee4af3","e58e32c0c463c4a80ab2c5b8","e599e5be0e803df853880ead","e59e3f01c532bcaaad9474bb","e5c4e2cdb9aab1baff892215","e5cc980af8cb5f17c8b188b5","e5f40ee2d6877f4c3ca34f41","e632402687dc8950bba78167","e6351650f5a7130b1e2cc8b0","e681b50c799662ba9154f2a8","e7a42fbd603618dbafd52a37","e7b7ba26306c51ac6b90e272","e88fdbaec77a76ab88a89487","e8c0b2b95ef94c3f7e2aaccc","eadff0ae3ae175852fefc8a5","eb8abfb4f36d611ef72d04fc","ebc6891538d4a58dc17e5847","ee765106683d61fc6e8374ca","efbbc19014d2536a958d18d0","efe2394174d4f9ed055845a6","f0cb813f65f2a07842c055ec","f0dd336fbc3b2555bbea2eb6","f0df5d481750c3831d100beb","f139894724ba4afb42bc644a","f145486ed18a0a0181b8faa5","f1b19ab5040a3d881cf9eef6","f1b51a191d055cfc0b184dbd","f200658ac2ddac97fb07cdcc","f2036abcfc1e14ee5bcb6f26","f29a892b71f85bd4d0e90eea","f385b35cc16ef972291d3603","f3896fc0fd46e1412209b8e1","f3a744af877f2aedc75426c7","f3af6ff2f1f19c400436221e","f417735b45f15c6ee4c1119c","f495422843b53db605aae7fe","f4b260f66e1b6f1d26194dcf","f4b712f584b8e27033dd6c9a","f4be971e446976ec67f05358","f662a514702e642e305b37d0","f76e996f2fc90b67290346c4","f76fd2bf53c471d4966fe297","f7bfe7722c481583aacde317","f7cf1ea76250b9d3cb3a9dfd","f7dbe77faad21c3c1efe8f21","f81bf05d734b25d6a1855dad","f820fe0a728dfdad2b090c01","f82256761decfe4e75e5a4eb","f88cd05c4613d88cab60e66a","f8e0b13e6581c1b316806b64","faad5c4487ff246de5c062d6","faf4e4d6fc233b3e8889962b","fb24998e2445654ba4ce7af3","fb972a6556c6f9ae86e38d11","fc0753196f4e758fd838f34d","fc25e412052abb2a278fccd1","fd4c3063ec7429013785a547","fd6fa6b9b3a6ab1787e0817c","fda2313f618afc784ecc946b","fdbcc7527cdca581b461cb6d","fec502aa7a2e8cfde3bd852b","ff4799af71c81a03fe7ed372","ffc8ab0ac39e008dcee89bf3","ffed76dcf9e5623be8c20cb2"],"rows":{"B01":["c548aac0433c40339a7e74e1","7e5a983cf1f6791fa73fcb31"],"B02":["5fc60d1e0482b52c41ab6f8d","3a7d8def68bed08b024289eb"],"B03":["8c1dc4bfedbd343643fba38d","8d5772277c112f09ffd4a895"],"B04":["e5f7fbd78eba459b60e11813","e012dac10713822eeb4a7575"],"B05":["e5f7fbd78eba459b60e11813","49b108bc5960b8661545e5e4"],"B06":["e5f7fbd78eba459b60e11813","b60fd1482e162e9181086713"],"B07":["b6383d8569992c1a6c8e3270","2ee26bc5380cd3d6b2670150"],"B08":["b6383d8569992c1a6c8e3270","982bbbd955c5e639b1418861"],"B09":["b6383d8569992c1a6c8e3270","7e5f5247b3ddc15c55063a4d"],"B10":["2c9b1fe1add15e53d2995b67","55fe702a1367546bdf3fde72"],"B11":["2c9b1fe1add15e53d2995b67","e1501435027454e1ecd8698f"],"B12":["2c9b1fe1add15e53d2995b67","92f12c688745eb69977774cb"],"B13":["2c9b1fe1add15e53d2995b67","518796206a367331cded05a8"],"B14":["2c9b1fe1add15e53d2995b67","8805aebc1045c11b721bf2d0"],"B15":["9a4abb8361172fec7e1ae647","07a04889f1c8162a1becbb3f"],"B16":["63f422b367b5ca9fe2cd1868","905c6387b51b7a7ae6536223"],"B17":["aacae583cb11c39d6662e0de","52be0c66963871c13d5adc9d"],"B18":["3a18b6e7ae038646019a173e","0750c4742a42d3092b4833c2"],"B19":["3a18b6e7ae038646019a173e","c2b9778746fd71b64a800b30"],"B20":["3a18b6e7ae038646019a173e","84c89c01ae5f3f1938d1c25d"],"B21":["3a18b6e7ae038646019a173e","e069c5d568cdc97a962a0080"],"B22":["3a18b6e7ae038646019a173e","bd424b8832b9dd09decb1794"],"B23":["74befbfa0a1755e9e4aadb81","55fe702a1367546bdf3fde72"],"B24":["74befbfa0a1755e9e4aadb81","3e7d73c21500946091b0db3f"],"B25":["74befbfa0a1755e9e4aadb81","cec3241db946c948b669a48b"],"B26":["74befbfa0a1755e9e4aadb81","d3f101ed1f87126cd66e8b8a"],"B27":["74befbfa0a1755e9e4aadb81","764df954a7f35f401a598779"],"B28":["74befbfa0a1755e9e4aadb81","fca37dde597825ce9d2ea145"],"B29":["74befbfa0a1755e9e4aadb81","3d6c94fb3355f43b3014b61d"],"B45":["9e0aa075c49794c894670960","cea0593b93d945489bf8d81b"],"B46":["9e0aa075c49794c894670960","379f9bd62dba976091e33d1f"],"B47":["9e0aa075c49794c894670960","0d15ad7651ef1b2c81d2d782"],"B48":["9e0aa075c49794c894670960","f7e531f7fc8a92b78cb7c697"],"B49":["9e0aa075c49794c894670960","3fcc7724e1072e065bd4848d"],"B92":["597266002b4cff6dc4e1e419","4ee1ac2d9e62812de2a5255a"],"B93":["f1f4846db4716dfc4e82685f","1ae9167792c69332ea9fd7d4"],"B94":["f1f4846db4716dfc4e82685f","19862195825af02fe2406b20"],"B95":["f1f4846db4716dfc4e82685f","c787c775fd1e8d970541d582"],"B96":["f1f4846db4716dfc4e82685f","59df54857b555eee675100be"],"B97":["f1f4846db4716dfc4e82685f","6bc9b5ff58e8d6b0946d0fcc"],"B98":["f1f4846db4716dfc4e82685f","6f218e039632c67aa6378ea4"],"B410":["5d689481baa8a8108367b893","32062d19dab317a6181cf1a5"],"B411":["13daa4c58304ea96d5e117ae","0f0356be872192b42ee2d279"],"B412":["13daa4c58304ea96d5e117ae","b45c6414c525ea83b1c4fd51"],"B413":["13daa4c58304ea96d5e117ae","1749fe7f6733b63e513f47ba"],"B414":["13daa4c58304ea96d5e117ae","154daf71a773d37cdfc3619e"],"B463":["20abf1c2ba81d3a7312d5553","f5396537c9be41f150987a6a"],"B464":["20abf1c2ba81d3a7312d5553","c24f6380abdb8a7390e0cf9b"],"B465":["20abf1c2ba81d3a7312d5553","4fa77a6cbf7ee10e505f3b30"],"B466":["20abf1c2ba81d3a7312d5553","2fbde006f721c91f55223f67"],"B467":["06e88b969248098149be3866","3a6754fd3bde1df54f7bca18"],"B468":["20abf1c2ba81d3a7312d5553","ca6a12ceb3e73a30e5c6c474"],"B469":["06e88b969248098149be3866","b58fa1fa4ebfc767cc88f72f"],"B470":["20abf1c2ba81d3a7312d5553","09179f9e78b1d314574c3963"],"B471":["06e88b969248098149be3866","0028fddb554635f50c8548c2"],"B472":["20abf1c2ba81d3a7312d5553","f1320614979117807df7570e"],"B473":["06e88b969248098149be3866","815205e0bd9bb17edab89729"],"B474":["20abf1c2ba81d3a7312d5553","f5925cef13100c200c2e4ab0"],"B475":["20abf1c2ba81d3a7312d5553","be706bf9200cc5fb9efb96bb"],"B476":["20abf1c2ba81d3a7312d5553","f35993589efd3211b7f9ce3b"],"B477":["20abf1c2ba81d3a7312d5553","ab7dada819c7e2d8307456d4"],"B478":["20abf1c2ba81d3a7312d5553","401cdbaeec0c55f4ef67a4db"],"B479":["20abf1c2ba81d3a7312d5553","67b84fcae0a6d4306e5132ab"],"B480":["20abf1c2ba81d3a7312d5553","9d3457f8785c92d338b93b8d"],"B481":["20abf1c2ba81d3a7312d5553","1ad80870b59637e444c1c40c"],"B482":["20abf1c2ba81d3a7312d5553","a56b2b1912c542547e657c62"],"B483":["20abf1c2ba81d3a7312d5553","e646a1a9718706c082c09d94"],"B484":["20abf1c2ba81d3a7312d5553","b3b344a309c23a34916273d4"],"B485":["20abf1c2ba81d3a7312d5553","c7ad08fd6d00f0f5cb2c17fe"],"B486":["20abf1c2ba81d3a7312d5553","2c09977c6f276187732056c7"],"B487":["20abf1c2ba81d3a7312d5553","1d95b7cb5a48c8f1e5b0e4e8"],"B488":["20abf1c2ba81d3a7312d5553","159f0737e22ea299f75310da"],"B489":["20abf1c2ba81d3a7312d5553","ca906c6bbce244deeb228ef9"],"B490":["20abf1c2ba81d3a7312d5553","7cf551f63de99f54093abdf2"],"B491":["5643a92eb5408f6e2bdc1b8a","b76bf2cccc86e73149298006"],"B492":["06e88b969248098149be3866","9911f7ded8b0d17c75e19d72"],"B493":["5643a92eb5408f6e2bdc1b8a","a5872a7555e34b95e06b0cc2"],"B509":["389f96dd10153b2c79a4c139","1c8fc28fac89b237b59a1b96"],"B510":["389f96dd10153b2c79a4c139","6783678c2ee33e8d4451751b"],"B511":["98353ed5f62e91a6cacba4b2","0b211d7cf53f80c923809bd3"],"B512":["98353ed5f62e91a6cacba4b2","77ec96a956ab48816987ed8e"],"B513":["389f96dd10153b2c79a4c139","21a04a21f7fee693e903c2a4"],"B514":["1e0d4f23b366145d92ffa07c","32062d19dab317a6181cf1a5"],"B515":["cd34be8f6078d99e047cc474","ce13c2355967cc994714dbe6"],"B516":["cd34be8f6078d99e047cc474","81f4680fb53dc57d9ba2f828"],"B517":["cd34be8f6078d99e047cc474","0e83d2ea77f99d7f98a4e9d7"],"B518":["bdb0cfe7e727c234557f30a7","b1e16486b9dbb738c10ded53"],"B519":["bdb0cfe7e727c234557f30a7","d6cac50a22e881ccd7adc42d"],"B520":["bdb0cfe7e727c234557f30a7","205198da13e36020b83055a4"],"B521":["bdb0cfe7e727c234557f30a7","e7941f59488a60e0ad2a8648"],"B522":["2b1ede8157fc091aaf04f75c","942ffb352e21f309d93319ed"],"B523":["532873b664316212caf24d72","6c8eca6e64bc8957259c2b98"],"B524":["30a9f28a5294ba8ccf084ee3","11240b3c817a3911267c90ea"],"B525":["30a9f28a5294ba8ccf084ee3","aeff5164b493fb7bb78a7ccf"],"B526":["30a9f28a5294ba8ccf084ee3","c1b0487f922b9037856a0af8"],"B527":["16643f4b699dde2805e2a651","a230f5a34564d9665c1a0ec5"],"B528":["16643f4b699dde2805e2a651","55657371d6bb55b8261bd5ac"],"B529":["82cb3a5697b7accfe74228b3","32062d19dab317a6181cf1a5"],"B530":["7c2b0db6ba97870cd5573248","15342c9750e062e6efcd7278"],"B531":["7c2b0db6ba97870cd5573248","d00c559ea69b2118f4100adc"],"B532":["14842243706809d9a7fef350","5af1b14eba681cae17555a09"],"B533":["14842243706809d9a7fef350","3c2446a9cb50d9ee9fdd62e9"],"B534":["14842243706809d9a7fef350","88b966d6756783bd7d9b6bbb"],"B535":["14842243706809d9a7fef350","64b36ee142e276914648393e"],"B536":["14842243706809d9a7fef350","7bf79004179d4b04e0410220"],"B537":["14842243706809d9a7fef350","56c41515f1f014f0ab88414d"],"B538":["14842243706809d9a7fef350","2324cb660deac9662fcca18e"],"B539":["14842243706809d9a7fef350","c44b9af162d806b6b4db1825"],"B540":["0bd631dcfe030747dae372a7","723ae224e71e45caa030c481"],"B541":["0bd631dcfe030747dae372a7","ac0021d5a1c5ddcf0921bc93"],"B542":["0bd631dcfe030747dae372a7","b21374a33df2ce78c02ec100"],"B543":["0bd631dcfe030747dae372a7","9d731402b651eb007820526f"],"B544":["0bd631dcfe030747dae372a7","1241dfd1db99b88bea75b7cf"],"B545":["0bd631dcfe030747dae372a7","446689c6cf40aa3b8dc91423"],"B546":["0bd631dcfe030747dae372a7","c820319b5a85a1799dfcaeb2"],"B547":["0bd631dcfe030747dae372a7","dc6782c564d9019101f87d47"],"B548":["0bd631dcfe030747dae372a7","ead1d1f0be537b7ff4642027"],"B549":["66f44799d918a7e802a65610","8edab7c2e0382acdb1afce24"],"B550":["29e1e320993f93e7c3b5a9ba","534b471aa5742b4fdb8ab75e"],"B551":["29e1e320993f93e7c3b5a9ba","1aa826db51e4cc597f315a03"],"B552":["1c870c9cf45f93fa545f4eb5","0b864bbee3c1fc9bf8f69fda"],"B553":["d668ac60b701a00bca3ce731","5f00b9615d0b3707e54fbff8"],"B554":["d668ac60b701a00bca3ce731","55fe702a1367546bdf3fde72"],"B555":["27750e52d7e5ecc6880fecbb","bda4032b658fdd3cecea2a8d"],"B556":["cf081251d9b409e39a04ccaa","c8a27abbb1597edb6f65685f"],"B573":["ab9d77c33411bc0cddb19e92","146cacaed5bb29778c9450a0"],"B580":["94a8826c5587fd60c08e010e","baec4d9512dceb06c6326d73"],"B581":["71d595dd3b4bb07e5fda4149","cc8aa0d7eabcf84f772f3ff9"],"B582":["f0b8c15c184fe3656868a5e2","59019584e9d9860237f7d202"],"B583":["a66bcb570effa5c834713a3f","942dd76d6a43d1a0ef9643e5"],"B584":["38332a643fcf7680baca80df","c88d888642c1837aa4cfdc86"],"B585":["38332a643fcf7680baca80df","c2601d693b8008d98f9c6f66"],"B586":["a66bcb570effa5c834713a3f","73c2273545b783b72a6ace28"],"B588":["b6b45560d59d3f19ff364e78","8c5762aaa499216ddd1bbc02"],"B590":["d69095f0022b29e7a9079017","55fe702a1367546bdf3fde72"],"B591":["d69095f0022b29e7a9079017","51eb4c593645d5dcfe0ca004"],"B592":["d69095f0022b29e7a9079017","d83327d46dddfd17ec4197e4"],"B593":["24592efe6a4160944315ecdd","9aa227576094c418afd9aebf"],"B594":["24592efe6a4160944315ecdd","ad5b8723c88509b8f0b5acbb"],"B595":["24592efe6a4160944315ecdd","e1959602c5889f4bb34ce317"],"B600":["5f147797e7f874ac67463530","0c33a1e614239b58632faa8b"],"B606":["ae02842d927b2ae1a294be5a","dfeb7f8424e2e8460ed1b234"],"B617":["4c9a090f83b880f52ded2565","ef23221a1e711491d2a01a2f"],"B618":["f990889eb457e74844cf4487","52d716b0f928fa449f591186"],"B619":["a6140b9edd829872b41eba2c","bf7880a85fb3497ee6bc5711"],"B758":["7f23283b206f8e9a348826c9","a508f10336526bae5edbd845"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
