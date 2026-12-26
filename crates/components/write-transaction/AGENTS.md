# write-transaction

`kamino-agent-component-write-transaction` owns write authorization and execution policy: intent validation, v2 confirmation digest (`kamino-write-confirmation/v2`), preview/one-time claim/TTL/clock regression, fee/rent/risk limits, single-sign verification, sending/resending the same frozen bytes, status lookup and terminal rules; it also has legacy v1 `ConfirmationTask`/`ExecutionTask`. No I/O, no clock; time and slots are injected by the Host as discrete events. It depends on `kernel`, `data`, and `task-contract`.

## Entries and contracts

- v2: `PositionTask`, `PositionPolicySession`/`PositionPolicyDecision`, `PositionPreview`, `PositionExecutionAuthority`, `position_confirmation_flow`, `position_policy_flow`, `position_execution_flow` (`src/position_task.rs`, `position_policy.rs`, `position_execution.rs`).
- v1: `ConfirmationTask`/`ExecutionTask`, `write_intent_flow`, `write_execution_flow` (`src/write_task.rs`).
- Key branches: `PositionTask::start`/`accept_plan`/`simulation_ready`/`load_original`/`resimulation_ready`/`claim`/`signature_verified`/`frozen`/`broadcast_*`/`status_*`; policy `decide`/`validate_plan`; intent `validate_intent`; digest canonical payload `canonical_payload`.
- `machine!` transition tables are not in the scanner rows; tables list observable guards and decisions inside functions, and state-machine entries follow the flows above and source.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B14` | intent network guard | when `intent.network() != Network::MainnetBeta` holds; caller receives `Err(WriteErrorCode::UnsupportedNetwork)` | `intent.network() != Network::MainnetBeta` | `crates/components/write-transaction/src/intent.rs:72` | input with `intent.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B15` | LiquidityBaseUnits arm | value matches `(WriteOperation::DepositCollateral, AmountSpec::LiquidityBaseUnits(value))`; caller receives `Err(WriteErrorCode::InvalidAmount)` | `(WriteOperation::DepositCollateral, AmountSpec::LiquidityBaseUnits(value))` | `crates/components/write-transaction/src/intent.rs:76` | a value like `(WriteOperation::DepositCollateral, AmountSpec::LiquidityBa…` | impure ; partial: helper amount |
| `B16` | value guard | when `value == 0` holds; caller receives `Err(WriteErrorCode::InvalidAmount)` | `value == 0` | `crates/components/write-transaction/src/intent.rs:77` | input with `value == 0` true | impure ; partial: external read value |
| `B17` | CollateralBaseUnits arm | value matches `(WriteOperation::WithdrawCollateral, AmountSpec::CollateralBaseUnits(value))`; caller receives `Err(WriteErrorCode::InvalidAmount)` | `(WriteOperation::WithdrawCollateral, AmountSpec::CollateralBaseUnits(value))` | `crates/components/write-transaction/src/intent.rs:81` | a value like `(WriteOperation::WithdrawCollateral, AmountSpec::Collateral…` | impure ; partial: helper amount |
| `B18` | value guard | when `value == 0` holds; caller receives `Err(WriteErrorCode::InvalidAmount)` | `value == 0` | `crates/components/write-transaction/src/intent.rs:82` | input with `value == 0` true | impure ; partial: external read value |
| `B19` | AllCollateral) arm | value matches `(WriteOperation::WithdrawCollateral, AmountSpec::AllCollateral)`; enters this arm and continues | `(WriteOperation::WithdrawCollateral, AmountSpec::AllCollateral)` | `crates/components/write-transaction/src/intent.rs:86` | a value like `(WriteOperation::WithdrawCollateral, AmountSpec::AllCollate…` | impure ; partial: helper amount |
| `B20` | LiquidityBaseUnits arm | value matches `(WriteOperation::DepositCollateral, AmountSpec::CollateralBaseUnits(_)) \| (WriteOperation…`; caller receives `Err(WriteErrorCode::InvalidAmount)` | `(WriteOperation::DepositCollateral, AmountSpec::CollateralBaseUnits(_))         \| (WriteOperation::DepositCollateral, AmountSpec::AllCollateral)         \| (WriteOperation::WithdrawCollateral, AmountSpec::LiquidityBaseUnits(_))` | `crates/components/write-transaction/src/intent.rs:87` | a value like `(WriteOperation::DepositCollateral, AmountSpec::CollateralB…` | impure ; partial: helper amount |
| `B21` | CreateNew arm | value matches `(WriteOperation::WithdrawCollateral, ObligationResolution::CreateNew { .. })`; caller receives `Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw)` | `(WriteOperation::WithdrawCollateral, ObligationResolution::CreateNew { .. })` | `crates/components/write-transaction/src/intent.rs:94` | a value like `(WriteOperation::WithdrawCollateral, ObligationResolution::…` | impure ; partial: helper obligation_resolution |
| `B22` | CreateNew arm | value matches `( _, ObligationResolution::CreateNew { tag, id, create_user_metadata: _, pda: _, }, )`; caller receives `Err(WriteErrorCode::ObligationInitUnsupported)` | `(             _,             ObligationResolution::CreateNew {                 tag,                 id,                 create_user_metadata: _,                 pda: _,             },         )` | `crates/components/write-transaction/src/intent.rs:97` | a value like `( _, ObligationResolution::CreateNew { tag, id, create_user…` | impure ; partial: helper obligation_resolution |
| `B23` | tag id guard | when `*tag != 0 \|\| *id != 0` holds; caller receives `Err(WriteErrorCode::ObligationInitUnsupported)` | `*tag != 0 \|\| *id != 0` | `crates/components/write-transaction/src/intent.rs:106` | input with `*tag != 0 \|\| *id != 0` true | impure ; partial: external read id,tag |
| `B24` | UseExisting arm | value matches `(_, ObligationResolution::UseExisting { .. })`; enters this arm and continues | `(_, ObligationResolution::UseExisting { .. })` | `crates/components/write-transaction/src/intent.rs:110` | a value like `(_, ObligationResolution::UseExisting { .. })` | impure ; partial: helper obligation_resolution |
| `B60` | propagate error | when `account_bytes(plan.market())?` fails; the error from `account_bytes(plan.market())` is propagated | `account_bytes(plan.market())?` | `crates/components/write-transaction/src/position_digest.rs:477` | dependency returns Err for `account_bytes(plan.market())?` | impure ; partial: helper account_bytes |
| `B61` | Some arm | value matches `Some(obligation)`; arm yields `Some(account_bytes(obligation)?.to_vec())` | `Some(obligation)` | `crates/components/write-transaction/src/position_digest.rs:479` | a value like `Some(obligation)` | impure ; partial: helper obligation |
| `B62` | propagate error | when `account_bytes(obligation)?` fails; the error from `account_bytes(obligation)` is propagated | `account_bytes(obligation)?` | `crates/components/write-transaction/src/position_digest.rs:479` | dependency returns Err for `account_bytes(obligation)?` | impure ; partial: helper account_bytes |
| `B63` | None arm | value matches `None`; arm yields `None, }; write_value(&mut out, "obligation", &option_bytes(obligation)); write_value(&mut out, "res…` | `None` | `crates/components/write-transaction/src/position_digest.rs:480` | a value like `None` | impure ; partial: helper obligation |
| `B64` | propagate error | when `account_bytes(plan.reserve())?` fails; the error from `account_bytes(plan.reserve())` is propagated | `account_bytes(plan.reserve())?` | `crates/components/write-transaction/src/position_digest.rs:483` | dependency returns Err for `account_bytes(plan.reserve())?` | impure ; partial: helper account_bytes |
| `B65` | propagate error | when `mint_bytes(plan.liquidity_mint())?` fails; the error from `mint_bytes(plan.liquidity_mint())` is propagated | `mint_bytes(plan.liquidity_mint())?` | `crates/components/write-transaction/src/position_digest.rs:487` | dependency returns Err for `mint_bytes(plan.liquidity_mint())?` | impure ; partial: helper liquidity_mint |
| `B66` | UseExisting arm | value matches `kamino_agent_data::write::ObligationResolution::UseExisting { address }`; enters this arm and continues | `kamino_agent_data::write::ObligationResolution::UseExisting { address }` | `crates/components/write-transaction/src/position_digest.rs:496` | a value like `kamino_agent_data::write::ObligationResolution::UseExisting…` | impure ; partial: helper obligation_resolution |
| `B67` | propagate error | when `account_bytes(address)?` fails; the error from `account_bytes(address)` is propagated | `account_bytes(address)?` | `crates/components/write-transaction/src/position_digest.rs:501` | dependency returns Err for `account_bytes(address)?` | impure ; partial: external read address |
| `B68` | CreateNew arm | value matches `kamino_agent_data::write::ObligationResolution::CreateNew { pda, tag, id, create_user_met…`; enters this arm and continues | `kamino_agent_data::write::ObligationResolution::CreateNew {             pda,             tag,             id,             create_user_metadata,         }` | `crates/components/write-transaction/src/position_digest.rs:508` | a value like `kamino_agent_data::write::ObligationResolution::CreateNew {…` | impure ; partial: helper obligation_resolution |
| `B69` | propagate error | when `account_bytes(pda)?` fails; the error from `account_bytes(pda)` is propagated | `account_bytes(pda)?` | `crates/components/write-transaction/src/position_digest.rs:519` | dependency returns Err for `account_bytes(pda)?` | impure ; partial: external read pda |
| `B70` | propagate error | when `instruction_item(instruction)?` fails; the error from `instruction_item(instruction)` is propagated | `instruction_item(instruction)?` | `crates/components/write-transaction/src/position_digest.rs:533` | dependency returns Err for `instruction_item(instruction)?` | impure ; partial: external read instruction |
| `B88` | position_policy_flow State guard | when `self.state != position_policy_flow::State::Requested` holds; caller receives `Err(contract_violation())` | `self.state != position_policy_flow::State::Requested` | `crates/components/write-transaction/src/position_policy.rs:213` | input with `self.state != position_policy_flow::State::Requested` true | state |
| `B89` | request scope guard | when `request.scope().config_id.0.is_empty() \|\| request.scope().network != Network::MainnetBeta` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `request.scope().config_id.0.is_empty() \|\| request.scope().network != Network::MainnetBeta` | `crates/components/write-transaction/src/position_policy.rs:218` | input with `request.scope().config_id.0.is_empty() \|\| request.scope().n…` true | impure ; partial: helper scope |
| `B90` | outcome accepted guard | when `!outcome.accepted` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted` | `crates/components/write-transaction/src/position_policy.rs:222` | input with `!outcome.accepted` true | impure ; partial: external read outcome.accepted |
| `B91` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Refused` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Refused` | `crates/components/write-transaction/src/position_policy.rs:226` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B92` | Simulate arm | value matches `PositionMode::Simulate`; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `PositionMode::Simulate` | `crates/components/write-transaction/src/position_policy.rs:232` | a value like `PositionMode::Simulate` | impure ; partial: helper mode |
| `B93` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::SimulateRequested` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted                     \|\| outcome.state != position_policy_flow::State::SimulateRequested` | `crates/components/write-transaction/src/position_policy.rs:234` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B94` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Permitted` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Permitted` | `crates/components/write-transaction/src/position_policy.rs:240` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B95` | Execute arm | value matches `PositionMode::Execute(digest)`; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `PositionMode::Execute(digest)` | `crates/components/write-transaction/src/position_policy.rs:245` | a value like `PositionMode::Execute(digest)` | impure ; partial: helper mode |
| `B96` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::ExecuteRequested` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted                     \|\| outcome.state != position_policy_flow::State::ExecuteRequested` | `crates/components/write-transaction/src/position_policy.rs:247` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B97` | Disabled arm | value matches `PositionExecutionAuthority::Disabled`; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `PositionExecutionAuthority::Disabled` | `crates/components/write-transaction/src/position_policy.rs:253` | a value like `PositionExecutionAuthority::Disabled` | pure |
| `B98` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Refused` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted                             \|\| outcome.state != position_policy_flow::State::Refused` | `crates/components/write-transaction/src/position_policy.rs:255` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B99` | ExplicitlyAuthorized arm | value matches `PositionExecutionAuthority::ExplicitlyAuthorized`; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `PositionExecutionAuthority::ExplicitlyAuthorized` | `crates/components/write-transaction/src/position_policy.rs:262` | a value like `PositionExecutionAuthority::ExplicitlyAuthorized` | pure |
| `B100` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::ExecuteAuthorized` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted                             \|\| outcome.state != position_policy_flow::State::ExecuteAuthorized` | `crates/components/write-transaction/src/position_policy.rs:264` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | impure ; partial: external read outcome.accepted,outcome.state |
| `B101` | outcome accepted guard | when `!outcome.accepted \|\| outcome.state != position_policy_flow::State::Permitted` holds; caller receives `Err(outcome.error.unwrap_or_else(contract_violation))` | `!outcome.accepted                             \|\| outcome.state != position_policy_flow::State::Permitted` | `crates/components/write-transaction/src/position_policy.rs:270` | input with `!outcome.accepted \|\| outcome.state != position_policy_flow:…` true | pure |
| `B105` | plan scope guard | when `plan.scope() != request.scope() \|\| plan.action() != request.action() \|\| plan.market() != request.ma…` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `plan.scope() != request.scope()         \|\| plan.action() != request.action()         \|\| plan.market() != request.market()         \|\| plan.reserve() != request.reserve()` | `crates/components/write-transaction/src/position_policy.rs:322` | input with `plan.scope() != request.scope() \|\| plan.action() != request…` true | impure ; partial: helper action |
| `B106` | required_obligation request guard | when `let Some(required_obligation) = request.obligation()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `let Some(required_obligation) = request.obligation()` | `crates/components/write-transaction/src/position_policy.rs:331` | input with `let Some(required_obligation) = request.obligation()` true | impure ; partial: helper obligation |
| `B107` | plan obligation guard | when `plan.obligation() != Some(required_obligation)` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `plan.obligation() != Some(required_obligation)` | `crates/components/write-transaction/src/position_policy.rs:332` | input with `plan.obligation() != Some(required_obligation)` true | impure ; partial: external read required_obligation |
| `B108` | request_wallet request guard | when `let Some(request_wallet) = request.wallet()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `let Some(request_wallet) = request.wallet()` | `crates/components/write-transaction/src/position_policy.rs:338` | input with `let Some(request_wallet) = request.wallet()` true | impure ; partial: helper wallet |
| `B109` | plan wallet guard | when `plan.wallet() != request_wallet \|\| plan.payer() != request_wallet \|\| plan.signer() != request_wallet` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `plan.wallet() != request_wallet             \|\| plan.payer() != request_wallet             \|\| plan.signer() != request_wallet` | `crates/components/write-transaction/src/position_policy.rs:339` | input with `plan.wallet() != request_wallet \|\| plan.payer() != request_…` true | impure ; partial: external read request_wallet |
| `B110` | plan quote guard | when `!plan.quote().matches_action(plan.action())` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `!plan.quote().matches_action(plan.action())` | `crates/components/write-transaction/src/position_policy.rs:348` | input with `!plan.quote().matches_action(plan.action())` true | impure ; partial: helper action |
| `B111` | Deposit arm | value matches `(PositionAction::Deposit(amount), PositionQuote::Deposit(quote))`; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `(PositionAction::Deposit(amount), PositionQuote::Deposit(quote))` | `crates/components/write-transaction/src/position_policy.rs:354` | a value like `(PositionAction::Deposit(amount), PositionQuote::Deposit(qu…` | impure ; partial: helper action |
| `B112` | quote requested_liquidity guard | when `quote.requested_liquidity() != amount.get()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `quote.requested_liquidity() != amount.get()` | `crates/components/write-transaction/src/position_policy.rs:355` | input with `quote.requested_liquidity() != amount.get()` true | impure ; partial: external read amount,quote |
| `B113` | Withdraw arm | value matches `( PositionAction::Withdraw(WithdrawAmount::Collateral(amount)), PositionQuote::Withdraw(q…`; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `(             PositionAction::Withdraw(WithdrawAmount::Collateral(amount)),             PositionQuote::Withdraw(quote),         )` | `crates/components/write-transaction/src/position_policy.rs:361` | a value like `( PositionAction::Withdraw(WithdrawAmount::Collateral(amoun…` | impure ; partial: helper action |
| `B114` | quote actual_collateral guard | when `quote.actual_collateral() != amount.get()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `quote.actual_collateral() != amount.get()` | `crates/components/write-transaction/src/position_policy.rs:365` | input with `quote.actual_collateral() != amount.get()` true | impure ; partial: external read amount,quote |
| `B115` | Withdraw arm | value matches `(PositionAction::Withdraw(WithdrawAmount::All), PositionQuote::Withdraw(quote))`; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `(PositionAction::Withdraw(WithdrawAmount::All), PositionQuote::Withdraw(quote))` | `crates/components/write-transaction/src/position_policy.rs:371` | a value like `(PositionAction::Withdraw(WithdrawAmount::All), PositionQuo…` | impure ; partial: helper action |
| `B116` | quote requested guard | when `quote.requested() != WithdrawAmount::All` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `quote.requested() != WithdrawAmount::All` | `crates/components/write-transaction/src/position_policy.rs:372` | input with `quote.requested() != WithdrawAmount::All` true | impure ; partial: external read quote |
| `B117` | Repay arm | value matches `(PositionAction::Repay(cap), PositionQuote::Repay(quote))`; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `(PositionAction::Repay(cap), PositionQuote::Repay(quote))` | `crates/components/write-transaction/src/position_policy.rs:378` | a value like `(PositionAction::Repay(cap), PositionQuote::Repay(quote))` | impure ; partial: helper action |
| `B118` | quote requested_cap guard | when `quote.requested_cap() != cap.get()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `quote.requested_cap() != cap.get()` | `crates/components/write-transaction/src/position_policy.rs:379` | input with `quote.requested_cap() != cap.get()` true | impure ; partial: external read cap,quote |
| `B119` | Borrow arm | value matches `(PositionAction::Borrow(net), PositionQuote::Borrow(quote))`; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `(PositionAction::Borrow(net), PositionQuote::Borrow(quote))` | `crates/components/write-transaction/src/position_policy.rs:385` | a value like `(PositionAction::Borrow(net), PositionQuote::Borrow(quote))` | impure ; partial: helper action |
| `B120` | quote requested_net_liquidity guard | when `quote.requested_net_liquidity() != net.get()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::InvalidAmount, })` | `quote.requested_net_liquidity() != net.get()` | `crates/components/write-transaction/src/position_policy.rs:386` | input with `quote.requested_net_liquidity() != net.get()` true | impure ; partial: external read net,quote |
| `B121` | default arm | value matches `_`; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `_` | `crates/components/write-transaction/src/position_policy.rs:392` | a value like `_` | impure ; partial: helper action |
| `B122` | policy policy_version guard | when `policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION) \|\| policy.max_transaction_bytes()…` holds; caller receives `Err(PositionError::UnsupportedConfiguration)` | `policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION)         \|\| policy.max_transaction_bytes() as usize != MAX_TRANSACTION_BYTES         \|\| policy.preview_ttl_millis() as i64 != PREVIEW_TTL_MILLIS` | `crates/components/write-transaction/src/position_policy.rs:399` | input with `policy.policy_version() != PolicyVersion(POSITION_POLICY_VE…` true | impure ; partial: external read MAX_TRANSACTION_BYTES,POSITION_POLICY_VERSION |
| `B123` | fees rent_lamports guard | when `fees.rent_lamports() != plan.total_rent_lamports()` holds; caller receives `Err(PositionError::Write { code: WriteErrorCode::ContractViolation, })` | `fees.rent_lamports() != plan.total_rent_lamports()` | `crates/components/write-transaction/src/position_policy.rs:406` | input with `fees.rent_lamports() != plan.total_rent_lamports()` true | impure ; partial: helper rent_lamports |
| `B124` | propagate error | when `PositionPolicySession::check_limits(policy, fee_lamports, plan.total_rent_lamports())?` fails; the error from `PositionPolicySession::check_limits(policy, fee_lamports, p…` is propagated | `PositionPolicySession::check_limits(policy, fee_lamports, plan.total_rent_lamports())?` | `crates/components/write-transaction/src/position_policy.rs:412` | dependency returns Err for `PositionPolicySession::check_limits(policy, fee_lamports, plan.total_…` | impure ; partial: helper check_limits |
| `B178` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:708` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B179` | started guard | when `self.started` holds; caller receives `Err(self.record_contract_error())` | `self.started` | `crates/components/write-transaction/src/position_task.rs:709` | input with `self.started` true | state |
| `B180` | error policy_error guard | when `let Some(error) = self.policy_error` holds; caller receives `self.finish_early(error, Vec::new())` | `let Some(error) = self.policy_error` | `crates/components/write-transaction/src/position_task.rs:713` | input with `let Some(error) = self.policy_error` true | state |
| `B181` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                 position_confirmation_flow::Event::PolicyRefused,                 Some(error),             )?` | `crates/components/write-transaction/src/position_task.rs:714` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::PolicyR…` | impure ; partial: external read error |
| `B182` | request wallet guard | when `self.request.wallet().is_none()` holds; caller receives `self.finish_early(error, Vec::new())` | `self.request.wallet().is_none()` | `crates/components/write-transaction/src/position_task.rs:720` | input with `self.request.wallet().is_none()` true | impure ; partial: helper wallet |
| `B183` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                 position_confirmation_flow::Event::PolicyRefused,                 Some(error),             )?` | `crates/components/write-transaction/src/position_task.rs:722` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::PolicyR…` | impure ; partial: helper Some |
| `B184` | propagate error | when `self.advance_confirmation(position_confirmation_flow::Event::PolicyPermitted, None)?` fails; the error from `self.advance_confirmation(position_confirmation_flow::Event…` is propagated | `self.advance_confirmation(position_confirmation_flow::Event::PolicyPermitted, None)?` | `crates/components/write-transaction/src/position_task.rs:728` | dependency returns Err for `self.advance_confirmation(position_confirmation_flow::Event::PolicyPe…` | impure ; partial: helper advance_confirmation |
| `B185` | Simulate) arm | value matches `Some(PositionPolicyDecision::Simulate)`; arm yields `Ok(PositionTaskStep::NextTask( PositionTaskRequirement::PlanPosition, ))` | `Some(PositionPolicyDecision::Simulate)` | `crates/components/write-transaction/src/position_task.rs:730` | a value like `Some(PositionPolicyDecision::Simulate)` | state |
| `B186` | Execute arm | value matches `Some(PositionPolicyDecision::Execute(digest))`; enters this arm and continues | `Some(PositionPolicyDecision::Execute(digest))` | `crates/components/write-transaction/src/position_task.rs:733` | a value like `Some(PositionPolicyDecision::Execute(digest))` | state |
| `B187` | propagate error | when `self.advance_execution(position_execution_flow::Event::StartOriginalLoad, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Star…` is propagated | `self.advance_execution(position_execution_flow::Event::StartOriginalLoad, None)?` | `crates/components/write-transaction/src/position_task.rs:734` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::StartOriginalL…` | impure ; partial: helper advance_execution |
| `B188` | None arm | value matches `None`; arm yields `Err(self.record_contract_error()), } }` | `None` | `crates/components/write-transaction/src/position_task.rs:739` | a value like `None` | state |
| `B191` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:779` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B192` | started plan_accepted guard | when `!self.started \|\| self.plan_accepted \|\| self.plan.is_some()` holds; caller receives `Err(self.record_contract_error())` | `!self.started \|\| self.plan_accepted \|\| self.plan.is_some()` | `crates/components/write-transaction/src/position_task.rs:780` | input with `!self.started \|\| self.plan_accepted \|\| self.plan.is_some()` true | state |
| `B193` | Simulate) arm | value matches `Some(PositionPolicyDecision::Simulate)`; arm updates: self.plan = Some(plan) | `Some(PositionPolicyDecision::Simulate)` | `crates/components/write-transaction/src/position_task.rs:784` | a value like `Some(PositionPolicyDecision::Simulate)` | state |
| `B194` | confirmation position_confirmation_flow… | when `self.confirmation != position_confirmation_flow::State::Permitted` holds; caller receives `Err(self.record_contract_error())` | `self.confirmation != position_confirmation_flow::State::Permitted` | `crates/components/write-transaction/src/position_task.rs:785` | input with `self.confirmation != position_confirmation_flow::State::Per…` true | state |
| `B195` | error validate_plan guard | when `let Err(error) = validate_plan(&self.request, &plan)` holds; caller receives `self.finish_failure(PositionStatus::Refused, error, Vec::new(), None)` | `let Err(error) = validate_plan(&self.request, &plan)` | `crates/components/write-transaction/src/position_task.rs:788` | input with `let Err(error) = validate_plan(&self.request, &plan)` true | impure ; partial: helper validate_plan |
| `B196` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                         position_confirmation_flow::Event::PolicyRefused,                         Some(error),                     )?` | `crates/components/write-transaction/src/position_task.rs:791` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::PolicyR…` | impure ; partial: external read error |
| `B197` | Execute arm | value matches `Some(PositionPolicyDecision::Execute(_))`; arm updates: self.plan = Some(plan) | `Some(PositionPolicyDecision::Execute(_))` | `crates/components/write-transaction/src/position_task.rs:804` | a value like `Some(PositionPolicyDecision::Execute(_))` | state |
| `B198` | execution position_execution_flow guard | when `self.execution != position_execution_flow::State::Replan \|\| self.confirmation != position_confirmat…` holds; caller receives `Err(self.record_contract_error())` | `self.execution != position_execution_flow::State::Replan                     \|\| self.confirmation != position_confirmation_flow::State::OriginalValidated` | `crates/components/write-transaction/src/position_task.rs:805` | input with `self.execution != position_execution_flow::State::Replan \|\|…` true | state |
| `B199` | error validate_plan guard | when `let Err(error) = validate_plan(&self.request, &plan)` holds; caller receives `self.finish_failure(PositionStatus::Refused, error, Vec::new(), None)` | `let Err(error) = validate_plan(&self.request, &plan)` | `crates/components/write-transaction/src/position_task.rs:810` | input with `let Err(error) = validate_plan(&self.request, &plan)` true | impure ; partial: helper validate_plan |
| `B200` | propagate error | when `self.advance_execution( position_execution_flow::Event::PlanRejected, Some(error), )?` fails; the error from `self.advance_execution( position_execution_flow::Event::Pla…` is propagated | `self.advance_execution(                         position_execution_flow::Event::PlanRejected,                         Some(error),                     )?` | `crates/components/write-transaction/src/position_task.rs:813` | dependency returns Err for `self.advance_execution( position_execution_flow::Event::PlanRejected,…` | impure ; partial: external read error |
| `B201` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                         position_confirmation_flow::Event::PolicyRefused,                         Some(error),                     )?` | `crates/components/write-transaction/src/position_task.rs:817` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::PolicyR…` | impure ; partial: external read error |
| `B202` | usage PositionPlanUsage guard | when `usage == PositionPlanUsage::SimulationOnly` holds; caller receives `self.finish_failure(PositionStatus::Refused, error, Vec::new(), None)` | `usage == PositionPlanUsage::SimulationOnly` | `crates/components/write-transaction/src/position_task.rs:823` | input with `usage == PositionPlanUsage::SimulationOnly` true | pure |
| `B203` | propagate error | when `self.advance_execution( position_execution_flow::Event::PlanRejected, Some(error), )?` fails; the error from `self.advance_execution( position_execution_flow::Event::Pla…` is propagated | `self.advance_execution(                         position_execution_flow::Event::PlanRejected,                         Some(error),                     )?` | `crates/components/write-transaction/src/position_task.rs:827` | dependency returns Err for `self.advance_execution( position_execution_flow::Event::PlanRejected,…` | impure ; partial: helper Some |
| `B204` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                         position_confirmation_flow::Event::PolicyRefused,                         Some(error),                     )?` | `crates/components/write-transaction/src/position_task.rs:831` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::PolicyR…` | impure ; partial: helper Some |
| `B205` | propagate error | when `self.advance_execution(position_execution_flow::Event::Replanned, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Repl…` is propagated | `self.advance_execution(position_execution_flow::Event::Replanned, None)?` | `crates/components/write-transaction/src/position_task.rs:840` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::Replanned, Non…` | impure ; partial: helper advance_execution |
| `B206` | None arm | value matches `None`; arm yields `Err(self.record_contract_error()), } }` | `None` | `crates/components/write-transaction/src/position_task.rs:845` | a value like `None` | state |
| `B235` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:1036` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B236` | request mode guard | when `self.request.mode().is_execute() \|\| self.confirmation != position_confirmation_flow::State::Permitt…` holds; caller receives `Err(self.record_contract_error())` | `self.request.mode().is_execute()             \|\| self.confirmation != position_confirmation_flow::State::Permitted             \|\| !self.plan_accepted             \|\| !self.compiled             \|\| self.receipt.is_some()` | `crates/components/write-transaction/src/position_task.rs:1037` | input with `self.request.mode().is_execute() \|\| self.confirmation != po…` true | impure ; partial: helper is_execute |
| `B237` | missing value | when `let Some(plan) = self.plan.clone() else` does not match; caller receives `Err(self.record_contract_error())` | `let Some(plan) = self.plan.clone() else` | `crates/components/write-transaction/src/position_task.rs:1045` | input missing `let Some(plan) = self.plan.clone() else` | state |
| `B238` | error validate_receipt guard | when `let Err(error) = self.validate_receipt(&plan, &receipt)` holds; caller receives `self.finish_failure(PositionStatus::SimulationFailed, error, Vec::new(), None)` | `let Err(error) = self.validate_receipt(&plan, &receipt)` | `crates/components/write-transaction/src/position_task.rs:1048` | input with `let Err(error) = self.validate_receipt(&plan, &receipt)` true | impure ; partial: external read plan |
| `B239` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                 position_confirmation_flow::Event::SimulationRejected,                 Some(error),             )?` | `crates/components/write-transaction/src/position_task.rs:1050` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::Simulat…` | impure ; partial: external read error |
| `B240` | plan_usage PositionPlanUsage guard | when `self.plan_usage == Some(PositionPlanUsage::SimulationOnly)` holds; caller receives `self.finish(ReportParts { status: PositionStatus::Simulated, submitted: Some(false), signatu…` | `self.plan_usage == Some(PositionPlanUsage::SimulationOnly)` | `crates/components/write-transaction/src/position_task.rs:1056` | input with `self.plan_usage == Some(PositionPlanUsage::SimulationOnly)` true | impure ; partial: helper Some |
| `B241` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::RestrictedSimulationAccepted, None, )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                 position_confirmation_flow::Event::RestrictedSimulationAccepted,                 None,             )?` | `crates/components/write-transaction/src/position_task.rs:1059` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::Restric…` | impure ; partial: helper advance_confirmation |
| `B242` | propagate error | when `issued_at .as_millis() .checked_add(PREVIEW_TTL_MILLIS) .map(Timestamp::from_millis) .ok_or_else(co…` fails; the error from `issued_at .as_millis() .checked_add(PREVIEW_TTL_MILLIS) .ma…` is propagated | `issued_at             .as_millis()             .checked_add(PREVIEW_TTL_MILLIS)             .map(Timestamp::from_millis)             .ok_or_else(contract_violation)?` | `crates/components/write-transaction/src/position_task.rs:1076` | dependency returns Err for `issued_at .as_millis() .checked_add(PREVIEW_TTL_MILLIS) .map(Timestam…` | impure ; partial: external read PREVIEW_TTL_MILLIS,contract_violation |
| `B243` | Ok arm | value matches `Ok(preview)`; arm yields `preview` | `Ok(preview)` | `crates/components/write-transaction/src/position_task.rs:1082` | a value like `Ok(preview)` | impure ; partial: external read plan |
| `B244` | Err arm | value matches `Err(error)`; arm updates: self.receipt = Some(receipt) | `Err(error)` | `crates/components/write-transaction/src/position_task.rs:1083` | a value like `Err(error)` | impure ; partial: external read plan |
| `B245` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                     position_confirmation_flow::Event::SimulationRejected,                     Some(error),                 )?` | `crates/components/write-transaction/src/position_task.rs:1085` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::Simulat…` | impure ; partial: external read error |
| `B246` | Ok arm | value matches `Ok(record)`; arm yields `record` | `Ok(record)` | `crates/components/write-transaction/src/position_task.rs:1098` | a value like `Ok(record)` | impure ; partial: helper record |
| `B247` | Err arm | value matches `Err(error)`; arm updates: self.receipt = Some(receipt) | `Err(error)` | `crates/components/write-transaction/src/position_task.rs:1099` | a value like `Err(error)` | impure ; partial: helper record |
| `B248` | propagate error | when `self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?` fails; the error from `self.advance_confirmation( position_confirmation_flow::Even…` is propagated | `self.advance_confirmation(                     position_confirmation_flow::Event::SimulationRejected,                     Some(error),                 )?` | `crates/components/write-transaction/src/position_task.rs:1101` | dependency returns Err for `self.advance_confirmation( position_confirmation_flow::Event::Simulat…` | impure ; partial: external read error |
| `B249` | propagate error | when `self.advance_confirmation(position_confirmation_flow::Event::SimulationAccepted, None)?` fails; the error from `self.advance_confirmation(position_confirmation_flow::Event…` is propagated | `self.advance_confirmation(position_confirmation_flow::Event::SimulationAccepted, None)?` | `crates/components/write-transaction/src/position_task.rs:1115` | dependency returns Err for `self.advance_confirmation(position_confirmation_flow::Event::Simulati…` | impure ; partial: helper advance_confirmation |
| `B282` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:1364` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B283` | request mode guard | when `!self.request.mode().is_execute() \|\| self.execution != position_execution_flow::State::LoadOriginal…` holds; caller receives `Err(self.record_contract_error())` | `!self.request.mode().is_execute()             \|\| self.execution != position_execution_flow::State::LoadOriginal             \|\| self.confirmation != position_confirmation_flow::State::Permitted` | `crates/components/write-transaction/src/position_task.rs:1365` | input with `!self.request.mode().is_execute() \|\| self.execution != posi…` true | impure ; partial: helper is_execute |
| `B284` | propagate error | when `self.advance_confirmation(position_confirmation_flow::Event::OriginalPresented, None)?` fails; the error from `self.advance_confirmation(position_confirmation_flow::Event…` is propagated | `self.advance_confirmation(position_confirmation_flow::Event::OriginalPresented, None)?` | `crates/components/write-transaction/src/position_task.rs:1372` | dependency returns Err for `self.advance_confirmation(position_confirmation_flow::Event::Original…` | impure ; partial: helper advance_confirmation |
| `B285` | propagate error | when `self.advance_execution(position_execution_flow::Event::OriginalLoaded, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Orig…` is propagated | `self.advance_execution(position_execution_flow::Event::OriginalLoaded, None)?` | `crates/components/write-transaction/src/position_task.rs:1373` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::OriginalLoaded…` | impure ; partial: helper advance_execution |
| `B286` | error confirmation_event guard | when `let Some((error, confirmation_event)) = self.original_record_error(&record, now)` holds; caller receives `match mint { Some(mint) => { self.finish_failure(PositionStatus::NeedsPreview, error, Vec::n…` | `let Some((error, confirmation_event)) = self.original_record_error(&record, now)` | `crates/components/write-transaction/src/position_task.rs:1375` | input with `let Some((error, confirmation_event)) = self.original_recor…` true | impure ; partial: helper original_record_error |
| `B287` | propagate error | when `self.advance_execution( position_execution_flow::Event::OriginalRejected, Some(error), )?` fails; the error from `self.advance_execution( position_execution_flow::Event::Ori…` is propagated | `self.advance_execution(                 position_execution_flow::Event::OriginalRejected,                 Some(error),             )?` | `crates/components/write-transaction/src/position_task.rs:1376` | dependency returns Err for `self.advance_execution( position_execution_flow::Event::OriginalRejec…` | impure ; partial: external read error |
| `B288` | propagate error | when `self.advance_confirmation(confirmation_event, Some(error))?` fails; the error from `self.advance_confirmation(confirmation_event, Some(error))` is propagated | `self.advance_confirmation(confirmation_event, Some(error))?` | `crates/components/write-transaction/src/position_task.rs:1380` | dependency returns Err for `self.advance_confirmation(confirmation_event, Some(error))?` | impure ; partial: external read confirmation_event,error |
| `B289` | Some arm | value matches `Some(mint)`; enters this arm and continues | `Some(mint)` | `crates/components/write-transaction/src/position_task.rs:1382` | a value like `Some(mint)` | pure |
| `B290` | None arm | value matches `None`; arm yields `self.finish_early(error, Vec::new()), }; } self.original_record = Some(record.clone());` | `None` | `crates/components/write-transaction/src/position_task.rs:1388` | a value like `None` | pure |
| `B291` | propagate error | when `self.advance_execution(position_execution_flow::Event::OriginalValid, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Orig…` is propagated | `self.advance_execution(position_execution_flow::Event::OriginalValid, None)?` | `crates/components/write-transaction/src/position_task.rs:1392` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::OriginalValid,…` | impure ; partial: helper advance_execution |
| `B292` | propagate error | when `self.advance_confirmation(position_confirmation_flow::Event::OriginalValid, None)?` fails; the error from `self.advance_confirmation(position_confirmation_flow::Event…` is propagated | `self.advance_confirmation(position_confirmation_flow::Event::OriginalValid, None)?` | `crates/components/write-transaction/src/position_task.rs:1393` | dependency returns Err for `self.advance_confirmation(position_confirmation_flow::Event::Original…` | impure ; partial: helper advance_confirmation |
| `B351` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:1773` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B352` | execution position_execution_flow guard | when `self.execution != position_execution_flow::State::ReadyToSign \|\| !self.identity_checked` holds; caller receives `Err(self.record_contract_error())` | `self.execution != position_execution_flow::State::ReadyToSign \|\| !self.identity_checked` | `crates/components/write-transaction/src/position_task.rs:1774` | input with `self.execution != position_execution_flow::State::ReadyToSi…` true | state |
| `B353` | error clock_window_error guard | when `let Some(error) = self.clock_window_error(now)` holds; caller receives `self.finish(ReportParts { status: PositionStatus::NeedsPreview, submitted: Some(false), sign…` | `let Some(error) = self.clock_window_error(now)` | `crates/components/write-transaction/src/position_task.rs:1778` | input with `let Some(error) = self.clock_window_error(now)` true | impure ; partial: helper clock_window_error |
| `B354` | propagate error | when `self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?` fails; the error from `self.advance_execution(position_execution_flow::Event::Clai…` is propagated | `self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?` | `crates/components/write-transaction/src/position_task.rs:1780` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::ClaimRejected,…` | impure ; partial: external read error |
| `B355` | accepted guard | when `!accepted` holds; caller receives `self.finish(ReportParts { status: PositionStatus::NeedsPreview, submitted: Some(false), sign…` | `!accepted` | `crates/components/write-transaction/src/position_task.rs:1793` | input with `!accepted` true | pure |
| `B356` | propagate error | when `self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?` fails; the error from `self.advance_execution(position_execution_flow::Event::Clai…` is propagated | `self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?` | `crates/components/write-transaction/src/position_task.rs:1796` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::ClaimRejected,…` | impure ; partial: helper Some |
| `B357` | propagate error | when `self.advance_execution(position_execution_flow::Event::ClaimAcquired, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Clai…` is propagated | `self.advance_execution(position_execution_flow::Event::ClaimAcquired, None)?` | `crates/components/write-transaction/src/position_task.rs:1809` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::ClaimAcquired,…` | impure ; partial: helper advance_execution |
| `B358` | propagate error | when `self.advance_confirmation(position_confirmation_flow::Event::Confirmed, None)?` fails; the error from `self.advance_confirmation(position_confirmation_flow::Event…` is propagated | `self.advance_confirmation(position_confirmation_flow::Event::Confirmed, None)?` | `crates/components/write-transaction/src/position_task.rs:1810` | dependency returns Err for `self.advance_confirmation(position_confirmation_flow::Event::Confirme…` | impure ; partial: helper advance_confirmation |
| `B385` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:1998` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B386` | execution position_execution_flow guard | when `self.execution != position_execution_flow::State::Frozen` holds; caller receives `Err(self.record_contract_error())` | `self.execution != position_execution_flow::State::Frozen` | `crates/components/write-transaction/src/position_task.rs:1999` | input with `self.execution != position_execution_flow::State::Frozen` true | state |
| `B387` | missing value | when `let Some(signature) = self.signature else` does not match; caller receives `Err(self.record_contract_error())` | `let Some(signature) = self.signature else` | `crates/components/write-transaction/src/position_task.rs:2003` | input missing `let Some(signature) = self.signature else` | state |
| `B388` | returned_signature signature guard | when `returned_signature != signature` holds; caller receives `Err(self.record_contract_error())` | `returned_signature != signature` | `crates/components/write-transaction/src/position_task.rs:2006` | input with `returned_signature != signature` true | impure ; partial: external read signature |
| `B389` | propagate error | when `self.advance_execution( position_execution_flow::Event::BroadcastSignatureMismatch, Some(error), )?` fails; the error from `self.advance_execution( position_execution_flow::Event::Bro…` is propagated | `self.advance_execution(                 position_execution_flow::Event::BroadcastSignatureMismatch,                 Some(error),             )?` | `crates/components/write-transaction/src/position_task.rs:2011` | dependency returns Err for `self.advance_execution( position_execution_flow::Event::BroadcastSign…` | impure ; partial: helper Some |
| `B390` | missing value | when `let Some(record) = self.original_record.as_ref() else` does not match; caller receives `Err(self.record_contract_error())` | `let Some(record) = self.original_record.as_ref() else` | `crates/components/write-transaction/src/position_task.rs:2015` | input missing `let Some(record) = self.original_record.as_ref() else` | state |
| `B391` | propagate error | when `self.advance_execution(position_execution_flow::Event::BroadcastAccepted, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Broa…` is propagated | `self.advance_execution(position_execution_flow::Event::BroadcastAccepted, None)?` | `crates/components/write-transaction/src/position_task.rs:2032` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::BroadcastAccep…` | impure ; partial: helper advance_execution |
| `B420` | propagate error | when `self.ensure_active()?` fails; the error from `self.ensure_active()` is propagated | `self.ensure_active()?` | `crates/components/write-transaction/src/position_task.rs:2232` | dependency returns Err for `self.ensure_active()?` | impure ; partial: helper ensure_active |
| `B421` | execution position_execution_flow guard | when `self.execution != position_execution_flow::State::Submitted` holds; caller receives `Err(self.record_contract_error())` | `self.execution != position_execution_flow::State::Submitted` | `crates/components/write-transaction/src/position_task.rs:2233` | input with `self.execution != position_execution_flow::State::Submitted` true | state |
| `B422` | propagate error | when `self.advance_execution(position_execution_flow::Event::StatusConfirmed, None)?` fails; the error from `self.advance_execution(position_execution_flow::Event::Stat…` is propagated | `self.advance_execution(position_execution_flow::Event::StatusConfirmed, None)?` | `crates/components/write-transaction/src/position_task.rs:2237` | dependency returns Err for `self.advance_execution(position_execution_flow::Event::StatusConfirme…` | impure ; partial: helper advance_execution |
| `B423` | propagate error | when `self.execution_digest_and_expiry()?` fails; the error from `self.execution_digest_and_expiry()` is propagated | `self.execution_digest_and_expiry()?` | `crates/components/write-transaction/src/position_task.rs:2238` | dependency returns Err for `self.execution_digest_and_expiry()?` | impure ; partial: helper execution_digest_and_expiry |
| `B442` | confirmation_terminal guard | when `confirmation_terminal(self.state)` holds; caller receives `self.state` | `confirmation_terminal(self.state)` | `crates/components/write-transaction/src/write_task.rs:200` | input with `confirmation_terminal(self.state)` true | impure ; partial: helper confirmation_terminal |
| `B443` | IntentValid arm | value matches `ConfirmationEvent::IntentValid`; arm yields `(write_intent_flow::Event::IntentValid, None)` | `ConfirmationEvent::IntentValid` | `crates/components/write-transaction/src/write_task.rs:205` | a value like `ConfirmationEvent::IntentValid` | pure |
| `B444` | Rejected arm | value matches `ConfirmationEvent::Rejected(code)`; arm yields `(write_intent_flow::Event::Rejected, Some(code))` | `ConfirmationEvent::Rejected(code)` | `crates/components/write-transaction/src/write_task.rs:206` | a value like `ConfirmationEvent::Rejected(code)` | pure |
| `B445` | TargetReadFailed arm | value matches `ConfirmationEvent::TargetReadFailed(code)`; enters this arm and continues | `ConfirmationEvent::TargetReadFailed(code)` | `crates/components/write-transaction/src/write_task.rs:207` | a value like `ConfirmationEvent::TargetReadFailed(code)` | pure |
| `B446` | Confirmed arm | value matches `ConfirmationEvent::Confirmed(digest)`; enters this arm and continues | `ConfirmationEvent::Confirmed(digest)` | `crates/components/write-transaction/src/write_task.rs:210` | a value like `ConfirmationEvent::Confirmed(digest)` | pure |
| `B447` | confirmation_digest digest guard | when `self.confirmation_digest == Some(digest)` holds; takes this branch and continues with the branch result | `self.confirmation_digest == Some(digest)` | `crates/components/write-transaction/src/write_task.rs:211` | input with `self.confirmation_digest == Some(digest)` true | impure ; partial: external read digest |
| `B448` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(self.confirmation_digest == Some(digest))` | `crates/components/write-transaction/src/write_task.rs:213` | input that matches none of the earlier predicates | impure ; partial: external read digest |
| `B449` | Declined arm | value matches `ConfirmationEvent::Declined`; arm yields `(write_intent_flow::Event::Declined, None)` | `ConfirmationEvent::Declined` | `crates/components/write-transaction/src/write_task.rs:220` | a value like `ConfirmationEvent::Declined` | pure |
| `B450` | Expired arm | value matches `ConfirmationEvent::Expired`; arm yields `( write_intent_flow::Event::Expired, Some(WriteErrorCode::ConfirmationExpired), )` | `ConfirmationEvent::Expired` | `crates/components/write-transaction/src/write_task.rs:221` | a value like `ConfirmationEvent::Expired` | pure |
| `B451` | DigestMismatch arm | value matches `ConfirmationEvent::DigestMismatch`; arm yields `( write_intent_flow::Event::DigestMismatch, Some(WriteErrorCode::ConfirmationDigestMismatch), )` | `ConfirmationEvent::DigestMismatch` | `crates/components/write-transaction/src/write_task.rs:225` | a value like `ConfirmationEvent::DigestMismatch` | pure |
| `B452` | TargetMismatch arm | value matches `ConfirmationEvent::TargetMismatch`; arm yields `(write_intent_flow::Event::TargetMismatch, None)` | `ConfirmationEvent::TargetMismatch` | `crates/components/write-transaction/src/write_task.rs:229` | a value like `ConfirmationEvent::TargetMismatch` | pure |
| `B453` | StateChanged arm | value matches `ConfirmationEvent::StateChanged`; arm yields `(write_intent_flow::Event::StateChanged, None)` | `ConfirmationEvent::StateChanged` | `crates/components/write-transaction/src/write_task.rs:230` | a value like `ConfirmationEvent::StateChanged` | pure |
| `B454` | BoundsExceeded arm | value matches `ConfirmationEvent::BoundsExceeded`; arm yields `( write_intent_flow::Event::BoundsExceeded, Some(WriteErrorCode::BoundsExceeded), )` | `ConfirmationEvent::BoundsExceeded` | `crates/components/write-transaction/src/write_task.rs:231` | a value like `ConfirmationEvent::BoundsExceeded` | pure |
| `B455` | PlanChangedWithinBounds arm | value matches `ConfirmationEvent::PlanChangedWithinBounds`; enters this arm and continues | `ConfirmationEvent::PlanChangedWithinBounds` | `crates/components/write-transaction/src/write_task.rs:235` | a value like `ConfirmationEvent::PlanChangedWithinBounds` | pure |
| `B456` | PlanChangedOutsideBounds arm | value matches `ConfirmationEvent::PlanChangedOutsideBounds`; arm yields `( write_intent_flow::Event::PlanChangedOutsideBounds, Some(WriteErrorCode::BoundsExceeded), )` | `ConfirmationEvent::PlanChangedOutsideBounds` | `crates/components/write-transaction/src/write_task.rs:238` | a value like `ConfirmationEvent::PlanChangedOutsideBounds` | pure |
| `B457` | missing value | when `let Some(next) = self.state.step(machine_event) else` does not match; caller receives `self.state` | `let Some(next) = self.state.step(machine_event) else` | `crates/components/write-transaction/src/write_task.rs:243` | input missing `let Some(next) = self.state.step(machine_event) else` | impure ; partial: helper step |
| `B458` | next valid_self guard | when `next == self.state && !valid_self` holds; caller receives `self.state` | `next == self.state && !valid_self` | `crates/components/write-transaction/src/write_task.rs:249` | input with `next == self.state && !valid_self` true | impure ; partial: external read next |
| `B459` | execution_terminal guard | when `execution_terminal(self.state)` holds; caller receives `self.contract_violation()` | `execution_terminal(self.state)` | `crates/components/write-transaction/src/write_task.rs:376` | input with `execution_terminal(self.state)` true | impure ; partial: helper execution_terminal |
| `B460` | PlanCompiled arm | value matches `ExecutionEvent::PlanCompiled`; arm yields `write_execution_flow::Event::PlanCompiled` | `ExecutionEvent::PlanCompiled` | `crates/components/write-transaction/src/write_task.rs:380` | a value like `ExecutionEvent::PlanCompiled` | pure |
| `B461` | CompileFailed arm | value matches `ExecutionEvent::CompileFailed(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::CompileFailed(code)` | `crates/components/write-transaction/src/write_task.rs:381` | a value like `ExecutionEvent::CompileFailed(code)` | pure |
| `B462` | SimulationPassed arm | value matches `ExecutionEvent::SimulationPassed`; arm yields `write_execution_flow::Event::SimulationPassed` | `ExecutionEvent::SimulationPassed` | `crates/components/write-transaction/src/write_task.rs:385` | a value like `ExecutionEvent::SimulationPassed` | pure |
| `B463` | SimulationRejected arm | value matches `ExecutionEvent::SimulationRejected(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::SimulationRejected(code)` | `crates/components/write-transaction/src/write_task.rs:386` | a value like `ExecutionEvent::SimulationRejected(code)` | pure |
| `B464` | SimulationChangedOutsideBounds arm | value matches `ExecutionEvent::SimulationChangedOutsideBounds`; arm updates: self.last_error = Some(WriteErrorCode::BoundsExceeded) | `ExecutionEvent::SimulationChangedOutsideBounds` | `crates/components/write-transaction/src/write_task.rs:390` | a value like `ExecutionEvent::SimulationChangedOutsideBounds` | pure |
| `B465` | IdentityMismatch arm | value matches `ExecutionEvent::IdentityMismatch`; arm updates: self.last_error = Some(WriteErrorCode::SignerIdentityMismatch) | `ExecutionEvent::IdentityMismatch` | `crates/components/write-transaction/src/write_task.rs:394` | a value like `ExecutionEvent::IdentityMismatch` | pure |
| `B466` | SignatureReceived arm | value matches `ExecutionEvent::SignatureReceived { signature, signer_public_key, }`; arm updates: self.last_error = Some(WriteErrorCode::SignerIdentityMismatch) | `ExecutionEvent::SignatureReceived {                 signature,                 signer_public_key,             }` | `crates/components/write-transaction/src/write_task.rs:398` | a value like `ExecutionEvent::SignatureReceived { signature, signer_publi…` | pure |
| `B467` | write_execution_flow State guard | when `self.state != write_execution_flow::State::AwaitingSignature \|\| self.signed_once` holds; caller receives `self.contract_violation()` | `self.state != write_execution_flow::State::AwaitingSignature \|\| self.signed_once` | `crates/components/write-transaction/src/write_task.rs:402` | input with `self.state != write_execution_flow::State::AwaitingSignatur…` true | state |
| `B468` | signer_public_key expected_signer guard | when `signer_public_key != self.expected_signer` holds; state updates: self.last_error = Some(WriteErrorCode::SignerIdentityMismatch) | `signer_public_key != self.expected_signer` | `crates/components/write-transaction/src/write_task.rs:406` | input with `signer_public_key != self.expected_signer` true | impure ; partial: external read signer_public_key |
| `B469` | fallback branch | when no earlier guard holds; state updates: self.signed_once = true | `!(signer_public_key != self.expected_signer)` | `crates/components/write-transaction/src/write_task.rs:409` | input that matches none of the earlier predicates | impure ; partial: external read signer_public_key |
| `B470` | SignerRejected arm | value matches `ExecutionEvent::SignerRejected(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::SignerRejected(code)` | `crates/components/write-transaction/src/write_task.rs:416` | a value like `ExecutionEvent::SignerRejected(code)` | pure |
| `B471` | SignerUnavailable arm | value matches `ExecutionEvent::SignerUnavailable(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::SignerUnavailable(code)` | `crates/components/write-transaction/src/write_task.rs:420` | a value like `ExecutionEvent::SignerUnavailable(code)` | pure |
| `B472` | SubmitAccepted arm | value matches `ExecutionEvent::SubmitAccepted(signature)`; arm updates: self.submitted_signature = Some(signature) | `ExecutionEvent::SubmitAccepted(signature)` | `crates/components/write-transaction/src/write_task.rs:424` | a value like `ExecutionEvent::SubmitAccepted(signature)` | pure |
| `B473` | signature guard | when `self.signature != Some(signature)` holds; caller receives `self.contract_violation()` | `self.signature != Some(signature)` | `crates/components/write-transaction/src/write_task.rs:425` | input with `self.signature != Some(signature)` true | impure ; partial: external read signature |
| `B474` | SubmitRejected arm | value matches `ExecutionEvent::SubmitRejected(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::SubmitRejected(code)` | `crates/components/write-transaction/src/write_task.rs:432` | a value like `ExecutionEvent::SubmitRejected(code)` | pure |
| `B475` | SubmitAmbiguous arm | value matches `ExecutionEvent::SubmitAmbiguous`; arm updates: self.last_error = Some(WriteErrorCode::SubmitUnknown) | `ExecutionEvent::SubmitAmbiguous` | `crates/components/write-transaction/src/write_task.rs:436` | a value like `ExecutionEvent::SubmitAmbiguous` | pure |
| `B476` | ExpiredBeforeBroadcast arm | value matches `ExecutionEvent::ExpiredBeforeBroadcast`; arm updates: self.last_error = Some(WriteErrorCode::ExpiredBeforeBroadcast) | `ExecutionEvent::ExpiredBeforeBroadcast` | `crates/components/write-transaction/src/write_task.rs:440` | a value like `ExecutionEvent::ExpiredBeforeBroadcast` | pure |
| `B477` | StatusConfirmed arm | value matches `ExecutionEvent::StatusConfirmed { slot }`; arm updates: self.slot = Some(slot) | `ExecutionEvent::StatusConfirmed { slot }` | `crates/components/write-transaction/src/write_task.rs:444` | a value like `ExecutionEvent::StatusConfirmed { slot }` | pure |
| `B478` | StatusFailed arm | value matches `ExecutionEvent::StatusFailed(code)`; arm updates: self.last_error = Some(code) | `ExecutionEvent::StatusFailed(code)` | `crates/components/write-transaction/src/write_task.rs:449` | a value like `ExecutionEvent::StatusFailed(code)` | pure |
| `B479` | StatusAbsent arm | value matches `ExecutionEvent::StatusAbsent`; arm yields `write_execution_flow::Event::StatusAbsent` | `ExecutionEvent::StatusAbsent` | `crates/components/write-transaction/src/write_task.rs:453` | a value like `ExecutionEvent::StatusAbsent` | pure |
| `B480` | PollTimeout arm | value matches `ExecutionEvent::PollTimeout`; arm updates: self.last_error = Some(WriteErrorCode::SubmitUnknown) | `ExecutionEvent::PollTimeout` | `crates/components/write-transaction/src/write_task.rs:454` | a value like `ExecutionEvent::PollTimeout` | pure |
| `B481` | DuplicateAccepted arm | value matches `ExecutionEvent::DuplicateAccepted`; arm yields `write_execution_flow::Event::DuplicateAccepted` | `ExecutionEvent::DuplicateAccepted` | `crates/components/write-transaction/src/write_task.rs:458` | a value like `ExecutionEvent::DuplicateAccepted` | pure |
| `B482` | ResendSameBytes arm | value matches `ExecutionEvent::ResendSameBytes`; arm yields `write_execution_flow::Event::ResendSameBytes` | `ExecutionEvent::ResendSameBytes` | `crates/components/write-transaction/src/write_task.rs:459` | a value like `ExecutionEvent::ResendSameBytes` | pure |
| `B483` | ExpiredWithoutStatus arm | value matches `ExecutionEvent::ExpiredWithoutStatus`; arm updates: self.last_error = Some(WriteErrorCode::NotConfirmed) | `ExecutionEvent::ExpiredWithoutStatus` | `crates/components/write-transaction/src/write_task.rs:460` | a value like `ExecutionEvent::ExpiredWithoutStatus` | pure |
| `B484` | missing value | when `let Some(next) = self.state.step(machine_event) else` does not match; caller receives `self.contract_violation()` | `let Some(next) = self.state.step(machine_event) else` | `crates/components/write-transaction/src/write_task.rs:465` | input missing `let Some(next) = self.state.step(machine_event) else` | impure ; partial: helper step |
| `B485` | next valid_self_transition guard | when `next == self.state && !valid_self_transition(self.state, machine_event)` holds; caller receives `ExecutionOutcome { state, error: Some(WriteErrorCode::ContractViolation), }` | `next == self.state && !valid_self_transition(self.state, machine_event)` | `crates/components/write-transaction/src/write_task.rs:468` | input with `next == self.state && !valid_self_transition(self.state, ma…` true | impure ; partial: external read next |

## Selection paths

```mermaid
flowchart TD
  E0(["write-transaction::validate_intent"])
  P1{"intent.network() != Network::MainnetBeta<br/>crates/components/write-transaction/src/intent.rs:72"}
  B14["B14 intent network guard"]
  E0 --> P1
  P1 -- "yes" --> B14
  P2{"(WriteOperation::DepositCollateral, AmountSpec::LiquidityBaseUnits(value))<br/>crates/components/write-transaction/src/intent.rs:76"}
  B15["B15 LiquidityBaseUnits arm"]
  E0 --> P2
  P2 -- "yes" --> B15
  P3{"value == 0<br/>crates/components/write-transaction/src/intent.rs:77"}
  B16["B16 value guard"]
  E0 --> P3
  P3 -- "yes" --> B16
  P4{"(WriteOperation::WithdrawCollateral, AmountSpec::CollateralBaseUnits(value))<br/>crates/components/write-transaction/src/intent.rs:81"}
  B17["B17 CollateralBaseUnits arm"]
  E0 --> P4
  P4 -- "yes" --> B17
  P5{"value == 0<br/>crates/components/write-transaction/src/intent.rs:82"}
  B18["B18 value guard"]
  E0 --> P5
  P5 -- "yes" --> B18
  P6{"(WriteOperation::WithdrawCollateral, AmountSpec::AllCollateral)<br/>crates/components/write-transaction/src/intent.rs:86"}
  B19["B19 AllCollateral) arm"]
  E0 --> P6
  P6 -- "yes" --> B19
  P7{"(WriteOperation::DepositCollateral, AmountSpec::CollateralBaseUnits(_)) &#124; (WriteOperation::DepositCollateral, AmountSpec::AllCollateral) &#124; (WriteOperation::WithdrawCollateral, AmountSpec::LiquidityBaseUnits(_))<br/>crates/components/write-transaction/src/intent.rs:87"}
  B20["B20 LiquidityBaseUnits arm"]
  E0 --> P7
  P7 -- "yes" --> B20
  P8{"(WriteOperation::WithdrawCollateral, ObligationResolution::CreateNew &#123; .. &#125;)<br/>crates/components/write-transaction/src/intent.rs:94"}
  B21["B21 CreateNew arm"]
  E0 --> P8
  P8 -- "yes" --> B21
  P9{"( _, ObligationResolution::CreateNew &#123; tag, id, create_user_metadata: _, pda: _, &#125;, )<br/>crates/components/write-transaction/src/intent.rs:97"}
  B22["B22 CreateNew arm"]
  E0 --> P9
  P9 -- "yes" --> B22
  P10{"*tag != 0 &#124;&#124; *id != 0<br/>crates/components/write-transaction/src/intent.rs:106"}
  B23["B23 tag id guard"]
  E0 --> P10
  P10 -- "yes" --> B23
  P11{"(_, ObligationResolution::UseExisting &#123; .. &#125;)<br/>crates/components/write-transaction/src/intent.rs:110"}
  B24["B24 UseExisting arm"]
  E0 --> P11
  P11 -- "yes" --> B24
```

```mermaid
flowchart TD
  E0(["write-transaction::canonical_payload"])
  P1{"account_bytes(plan.market())?<br/>crates/components/write-transaction/src/position_digest.rs:477"}
  B60["B60 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B60
  P2{"Some(obligation)<br/>crates/components/write-transaction/src/position_digest.rs:479"}
  B61["B61 Some arm"]
  E0 --> P2
  P2 -- "yes" --> B61
  P3{"account_bytes(obligation)?<br/>crates/components/write-transaction/src/position_digest.rs:479"}
  B62["B62 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B62
  P4{"None<br/>crates/components/write-transaction/src/position_digest.rs:480"}
  B63["B63 None arm"]
  E0 --> P4
  P4 -- "yes" --> B63
  P5{"account_bytes(plan.reserve())?<br/>crates/components/write-transaction/src/position_digest.rs:483"}
  B64["B64 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B64
  P6{"mint_bytes(plan.liquidity_mint())?<br/>crates/components/write-transaction/src/position_digest.rs:487"}
  B65["B65 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B65
  P7{"kamino_agent_data::write::ObligationResolution::UseExisting &#123; address &#125;<br/>crates/components/write-transaction/src/position_digest.rs:496"}
  B66["B66 UseExisting arm"]
  E0 --> P7
  P7 -- "yes" --> B66
  P8{"account_bytes(address)?<br/>crates/components/write-transaction/src/position_digest.rs:501"}
  B67["B67 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B67
  P9{"kamino_agent_data::write::ObligationResolution::CreateNew &#123; pda, tag, id, create_user_metadata, &#125;<br/>crates/components/write-transaction/src/position_digest.rs:508"}
  B68["B68 CreateNew arm"]
  E0 --> P9
  P9 -- "yes" --> B68
  P10{"account_bytes(pda)?<br/>crates/components/write-transaction/src/position_digest.rs:519"}
  B69["B69 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B69
  P11{"instruction_item(instruction)?<br/>crates/components/write-transaction/src/position_digest.rs:533"}
  B70["B70 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B70
```

```mermaid
flowchart TD
  E0(["write-transaction::decide"])
  P1{"self.state != position_policy_flow::State::Requested<br/>crates/components/write-transaction/src/position_policy.rs:213"}
  B88["B88 position_policy_flow State guard"]
  E0 --> P1
  P1 -- "yes" --> B88
  P2{"request.scope().config_id.0.is_empty() &#124;&#124; request.scope().network != Network::MainnetBeta<br/>crates/components/write-transaction/src/position_policy.rs:218"}
  B89["B89 request scope guard"]
  E0 --> P2
  P2 -- "yes" --> B89
  P3{"!outcome.accepted<br/>crates/components/write-transaction/src/position_policy.rs:222"}
  B90["B90 outcome accepted guard"]
  E0 --> P3
  P3 -- "yes" --> B90
  P4{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::Refused<br/>crates/components/write-transaction/src/position_policy.rs:226"}
  B91["B91 outcome accepted guard"]
  E0 --> P4
  P4 -- "yes" --> B91
  P5{"PositionMode::Simulate<br/>crates/components/write-transaction/src/position_policy.rs:232"}
  B92["B92 Simulate arm"]
  E0 --> P5
  P5 -- "yes" --> B92
  P6{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::SimulateRequested<br/>crates/components/write-transaction/src/position_policy.rs:234"}
  B93["B93 outcome accepted guard"]
  E0 --> P6
  P6 -- "yes" --> B93
  P7{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::Permitted<br/>crates/components/write-transaction/src/position_policy.rs:240"}
  B94["B94 outcome accepted guard"]
  E0 --> P7
  P7 -- "yes" --> B94
  P8{"PositionMode::Execute(digest)<br/>crates/components/write-transaction/src/position_policy.rs:245"}
  B95["B95 Execute arm"]
  E0 --> P8
  P8 -- "yes" --> B95
  P9{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::ExecuteRequested<br/>crates/components/write-transaction/src/position_policy.rs:247"}
  B96["B96 outcome accepted guard"]
  E0 --> P9
  P9 -- "yes" --> B96
  P10{"PositionExecutionAuthority::Disabled<br/>crates/components/write-transaction/src/position_policy.rs:253"}
  B97["B97 Disabled arm"]
  E0 --> P10
  P10 -- "yes" --> B97
  P11{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::Refused<br/>crates/components/write-transaction/src/position_policy.rs:255"}
  B98["B98 outcome accepted guard"]
  E0 --> P11
  P11 -- "yes" --> B98
  P12{"PositionExecutionAuthority::ExplicitlyAuthorized<br/>crates/components/write-transaction/src/position_policy.rs:262"}
  B99["B99 ExplicitlyAuthorized arm"]
  E0 --> P12
  P12 -- "yes" --> B99
  P13{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::ExecuteAuthorized<br/>crates/components/write-transaction/src/position_policy.rs:264"}
  B100["B100 outcome accepted guard"]
  E0 --> P13
  P13 -- "yes" --> B100
  P14{"!outcome.accepted &#124;&#124; outcome.state != position_policy_flow::State::Permitted<br/>crates/components/write-transaction/src/position_policy.rs:270"}
  B101["B101 outcome accepted guard"]
  E0 --> P14
  P14 -- "yes" --> B101
```

```mermaid
flowchart TD
  E0(["write-transaction::validate_plan"])
  P1{"plan.scope() != request.scope() &#124;&#124; plan.action() != request.action() &#124;&#124; plan.market() != request.market() &#124;&#124; plan.reserve() != request.reserve()<br/>crates/components/write-transaction/src/position_policy.rs:322"}
  B105["B105 plan scope guard"]
  E0 --> P1
  P1 -- "yes" --> B105
  P2{"let Some(required_obligation) = request.obligation()<br/>crates/components/write-transaction/src/position_policy.rs:331"}
  B106["B106 required_obligation request guard"]
  E0 --> P2
  P2 -- "yes" --> B106
  P3{"plan.obligation() != Some(required_obligation)<br/>crates/components/write-transaction/src/position_policy.rs:332"}
  B107["B107 plan obligation guard"]
  E0 --> P3
  P3 -- "yes" --> B107
  P4{"let Some(request_wallet) = request.wallet()<br/>crates/components/write-transaction/src/position_policy.rs:338"}
  B108["B108 request_wallet request guard"]
  E0 --> P4
  P4 -- "yes" --> B108
  P5{"plan.wallet() != request_wallet &#124;&#124; plan.payer() != request_wallet &#124;&#124; plan.signer() != request_wallet<br/>crates/components/write-transaction/src/position_policy.rs:339"}
  B109["B109 plan wallet guard"]
  E0 --> P5
  P5 -- "yes" --> B109
  P6{"!plan.quote().matches_action(plan.action())<br/>crates/components/write-transaction/src/position_policy.rs:348"}
  B110["B110 plan quote guard"]
  E0 --> P6
  P6 -- "yes" --> B110
  P7{"(PositionAction::Deposit(amount), PositionQuote::Deposit(quote))<br/>crates/components/write-transaction/src/position_policy.rs:354"}
  B111["B111 Deposit arm"]
  E0 --> P7
  P7 -- "yes" --> B111
  P8{"quote.requested_liquidity() != amount.get()<br/>crates/components/write-transaction/src/position_policy.rs:355"}
  B112["B112 quote requested_liquidity guard"]
  E0 --> P8
  P8 -- "yes" --> B112
  P9{"( PositionAction::Withdraw(WithdrawAmount::Collateral(amount)), PositionQuote::Withdraw(quote), )<br/>crates/components/write-transaction/src/position_policy.rs:361"}
  B113["B113 Withdraw arm"]
  E0 --> P9
  P9 -- "yes" --> B113
  P10{"quote.actual_collateral() != amount.get()<br/>crates/components/write-transaction/src/position_policy.rs:365"}
  B114["B114 quote actual_collateral guard"]
  E0 --> P10
  P10 -- "yes" --> B114
  P11{"(PositionAction::Withdraw(WithdrawAmount::All), PositionQuote::Withdraw(quote))<br/>crates/components/write-transaction/src/position_policy.rs:371"}
  B115["B115 Withdraw arm"]
  E0 --> P11
  P11 -- "yes" --> B115
  P12{"quote.requested() != WithdrawAmount::All<br/>crates/components/write-transaction/src/position_policy.rs:372"}
  B116["B116 quote requested guard"]
  E0 --> P12
  P12 -- "yes" --> B116
  P13{"(PositionAction::Repay(cap), PositionQuote::Repay(quote))<br/>crates/components/write-transaction/src/position_policy.rs:378"}
  B117["B117 Repay arm"]
  E0 --> P13
  P13 -- "yes" --> B117
  P14{"quote.requested_cap() != cap.get()<br/>crates/components/write-transaction/src/position_policy.rs:379"}
  B118["B118 quote requested_cap guard"]
  E0 --> P14
  P14 -- "yes" --> B118
  P15{"(PositionAction::Borrow(net), PositionQuote::Borrow(quote))<br/>crates/components/write-transaction/src/position_policy.rs:385"}
  B119["B119 Borrow arm"]
  E0 --> P15
  P15 -- "yes" --> B119
  P16{"quote.requested_net_liquidity() != net.get()<br/>crates/components/write-transaction/src/position_policy.rs:386"}
  B120["B120 quote requested_net_liquidity guard"]
  E0 --> P16
  P16 -- "yes" --> B120
  P17{"_<br/>crates/components/write-transaction/src/position_policy.rs:392"}
  B121["B121 default arm"]
  E0 --> P17
  P17 -- "yes" --> B121
  P18{"policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION) &#124;&#124; policy.max_transaction_bytes() as usize != MAX_TRANSACTION_BYTES &#124;&#124; policy.preview_ttl_millis() as i64 != PREVIEW_TTL_MILLIS<br/>crates/components/write-transaction/src/position_policy.rs:399"}
  B122["B122 policy policy_version guard"]
  E0 --> P18
  P18 -- "yes" --> B122
  P19{"fees.rent_lamports() != plan.total_rent_lamports()<br/>crates/components/write-transaction/src/position_policy.rs:406"}
  B123["B123 fees rent_lamports guard"]
  E0 --> P19
  P19 -- "yes" --> B123
  P20{"PositionPolicySession::check_limits(policy, fee_lamports, plan.total_rent_lamports())?<br/>crates/components/write-transaction/src/position_policy.rs:412"}
  B124["B124 propagate error"]
  E0 --> P20
  P20 -- "yes" --> B124
```

```mermaid
flowchart TD
  E0(["write-transaction::start"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:708"}
  B178["B178 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B178
  P2{"self.started<br/>crates/components/write-transaction/src/position_task.rs:709"}
  B179["B179 started guard"]
  E0 --> P2
  P2 -- "yes" --> B179
  P3{"let Some(error) = self.policy_error<br/>crates/components/write-transaction/src/position_task.rs:713"}
  B180["B180 error policy_error guard"]
  E0 --> P3
  P3 -- "yes" --> B180
  P4{"self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:714"}
  B181["B181 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B181
  P5{"self.request.wallet().is_none()<br/>crates/components/write-transaction/src/position_task.rs:720"}
  B182["B182 request wallet guard"]
  E0 --> P5
  P5 -- "yes" --> B182
  P6{"self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:722"}
  B183["B183 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B183
  P7{"self.advance_confirmation(position_confirmation_flow::Event::PolicyPermitted, None)?<br/>crates/components/write-transaction/src/position_task.rs:728"}
  B184["B184 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B184
  P8{"Some(PositionPolicyDecision::Simulate)<br/>crates/components/write-transaction/src/position_task.rs:730"}
  B185["B185 Simulate) arm"]
  E0 --> P8
  P8 -- "yes" --> B185
  P9{"Some(PositionPolicyDecision::Execute(digest))<br/>crates/components/write-transaction/src/position_task.rs:733"}
  B186["B186 Execute arm"]
  E0 --> P9
  P9 -- "yes" --> B186
  P10{"self.advance_execution(position_execution_flow::Event::StartOriginalLoad, None)?<br/>crates/components/write-transaction/src/position_task.rs:734"}
  B187["B187 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B187
  P11{"None<br/>crates/components/write-transaction/src/position_task.rs:739"}
  B188["B188 None arm"]
  E0 --> P11
  P11 -- "yes" --> B188
```

```mermaid
flowchart TD
  E0(["write-transaction::accept_plan"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:779"}
  B191["B191 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B191
  P2{"!self.started &#124;&#124; self.plan_accepted &#124;&#124; self.plan.is_some()<br/>crates/components/write-transaction/src/position_task.rs:780"}
  B192["B192 started plan_accepted guard"]
  E0 --> P2
  P2 -- "yes" --> B192
  P3{"Some(PositionPolicyDecision::Simulate)<br/>crates/components/write-transaction/src/position_task.rs:784"}
  B193["B193 Simulate) arm"]
  E0 --> P3
  P3 -- "yes" --> B193
  P4{"self.confirmation != position_confirmation_flow::State::Permitted<br/>crates/components/write-transaction/src/position_task.rs:785"}
  B194["B194 confirmation position_confirmation_flow…"]
  E0 --> P4
  P4 -- "yes" --> B194
  P5{"let Err(error) = validate_plan(&amp;self.request, &amp;plan)<br/>crates/components/write-transaction/src/position_task.rs:788"}
  B195["B195 error validate_plan guard"]
  E0 --> P5
  P5 -- "yes" --> B195
  P6{"self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:791"}
  B196["B196 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B196
  P7{"Some(PositionPolicyDecision::Execute(_))<br/>crates/components/write-transaction/src/position_task.rs:804"}
  B197["B197 Execute arm"]
  E0 --> P7
  P7 -- "yes" --> B197
  P8{"self.execution != position_execution_flow::State::Replan &#124;&#124; self.confirmation != position_confirmation_flow::State::OriginalValidated<br/>crates/components/write-transaction/src/position_task.rs:805"}
  B198["B198 execution position_execution_flow guard"]
  E0 --> P8
  P8 -- "yes" --> B198
  P9{"let Err(error) = validate_plan(&amp;self.request, &amp;plan)<br/>crates/components/write-transaction/src/position_task.rs:810"}
  B199["B199 error validate_plan guard"]
  E0 --> P9
  P9 -- "yes" --> B199
  P10{"self.advance_execution( position_execution_flow::Event::PlanRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:813"}
  B200["B200 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B200
  P11{"self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:817"}
  B201["B201 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B201
  P12{"usage == PositionPlanUsage::SimulationOnly<br/>crates/components/write-transaction/src/position_task.rs:823"}
  B202["B202 usage PositionPlanUsage guard"]
  E0 --> P12
  P12 -- "yes" --> B202
  P13{"self.advance_execution( position_execution_flow::Event::PlanRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:827"}
  B203["B203 propagate error"]
  E0 --> P13
  P13 -- "yes" --> B203
  P14{"self.advance_confirmation( position_confirmation_flow::Event::PolicyRefused, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:831"}
  B204["B204 propagate error"]
  E0 --> P14
  P14 -- "yes" --> B204
  P15{"self.advance_execution(position_execution_flow::Event::Replanned, None)?<br/>crates/components/write-transaction/src/position_task.rs:840"}
  B205["B205 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B205
  P16{"None<br/>crates/components/write-transaction/src/position_task.rs:845"}
  B206["B206 None arm"]
  E0 --> P16
  P16 -- "yes" --> B206
```

```mermaid
flowchart TD
  E0(["write-transaction::simulation_ready"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:1036"}
  B235["B235 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B235
  P2{"self.request.mode().is_execute() &#124;&#124; self.confirmation != position_confirmation_flow::State::Permitted &#124;&#124; !self.plan_accepted &#124;&#124; !self.compiled &#124;&#124; self.receipt.is_some()<br/>crates/components/write-transaction/src/position_task.rs:1037"}
  B236["B236 request mode guard"]
  E0 --> P2
  P2 -- "yes" --> B236
  P3{"let Some(plan) = self.plan.clone() else<br/>crates/components/write-transaction/src/position_task.rs:1045"}
  B237["B237 missing value"]
  E0 --> P3
  P3 -- "yes" --> B237
  P4{"let Err(error) = self.validate_receipt(&amp;plan, &amp;receipt)<br/>crates/components/write-transaction/src/position_task.rs:1048"}
  B238["B238 error validate_receipt guard"]
  E0 --> P4
  P4 -- "yes" --> B238
  P5{"self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:1050"}
  B239["B239 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B239
  P6{"self.plan_usage == Some(PositionPlanUsage::SimulationOnly)<br/>crates/components/write-transaction/src/position_task.rs:1056"}
  B240["B240 plan_usage PositionPlanUsage guard"]
  E0 --> P6
  P6 -- "yes" --> B240
  P7{"self.advance_confirmation( position_confirmation_flow::Event::RestrictedSimulationAccepted, None, )?<br/>crates/components/write-transaction/src/position_task.rs:1059"}
  B241["B241 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B241
  P8{"issued_at .as_millis() .checked_add(PREVIEW_TTL_MILLIS) .map(Timestamp::from_millis) .ok_or_else(contract_violation)?<br/>crates/components/write-transaction/src/position_task.rs:1076"}
  B242["B242 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B242
  P9{"Ok(preview)<br/>crates/components/write-transaction/src/position_task.rs:1082"}
  B243["B243 Ok arm"]
  E0 --> P9
  P9 -- "yes" --> B243
  P10{"Err(error)<br/>crates/components/write-transaction/src/position_task.rs:1083"}
  B244["B244 Err arm"]
  E0 --> P10
  P10 -- "yes" --> B244
  P11{"self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:1085"}
  B245["B245 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B245
  P12{"Ok(record)<br/>crates/components/write-transaction/src/position_task.rs:1098"}
  B246["B246 Ok arm"]
  E0 --> P12
  P12 -- "yes" --> B246
  P13{"Err(error)<br/>crates/components/write-transaction/src/position_task.rs:1099"}
  B247["B247 Err arm"]
  E0 --> P13
  P13 -- "yes" --> B247
  P14{"self.advance_confirmation( position_confirmation_flow::Event::SimulationRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:1101"}
  B248["B248 propagate error"]
  E0 --> P14
  P14 -- "yes" --> B248
  P15{"self.advance_confirmation(position_confirmation_flow::Event::SimulationAccepted, None)?<br/>crates/components/write-transaction/src/position_task.rs:1115"}
  B249["B249 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B249
```

```mermaid
flowchart TD
  E0(["write-transaction::load_original"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:1364"}
  B282["B282 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B282
  P2{"!self.request.mode().is_execute() &#124;&#124; self.execution != position_execution_flow::State::LoadOriginal &#124;&#124; self.confirmation != position_confirmation_flow::State::Permitted<br/>crates/components/write-transaction/src/position_task.rs:1365"}
  B283["B283 request mode guard"]
  E0 --> P2
  P2 -- "yes" --> B283
  P3{"self.advance_confirmation(position_confirmation_flow::Event::OriginalPresented, None)?<br/>crates/components/write-transaction/src/position_task.rs:1372"}
  B284["B284 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B284
  P4{"self.advance_execution(position_execution_flow::Event::OriginalLoaded, None)?<br/>crates/components/write-transaction/src/position_task.rs:1373"}
  B285["B285 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B285
  P5{"let Some((error, confirmation_event)) = self.original_record_error(&amp;record, now)<br/>crates/components/write-transaction/src/position_task.rs:1375"}
  B286["B286 error confirmation_event guard"]
  E0 --> P5
  P5 -- "yes" --> B286
  P6{"self.advance_execution( position_execution_flow::Event::OriginalRejected, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:1376"}
  B287["B287 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B287
  P7{"self.advance_confirmation(confirmation_event, Some(error))?<br/>crates/components/write-transaction/src/position_task.rs:1380"}
  B288["B288 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B288
  P8{"Some(mint)<br/>crates/components/write-transaction/src/position_task.rs:1382"}
  B289["B289 Some arm"]
  E0 --> P8
  P8 -- "yes" --> B289
  P9{"None<br/>crates/components/write-transaction/src/position_task.rs:1388"}
  B290["B290 None arm"]
  E0 --> P9
  P9 -- "yes" --> B290
  P10{"self.advance_execution(position_execution_flow::Event::OriginalValid, None)?<br/>crates/components/write-transaction/src/position_task.rs:1392"}
  B291["B291 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B291
  P11{"self.advance_confirmation(position_confirmation_flow::Event::OriginalValid, None)?<br/>crates/components/write-transaction/src/position_task.rs:1393"}
  B292["B292 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B292
```

```mermaid
flowchart TD
  E0(["write-transaction::claim"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:1773"}
  B351["B351 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B351
  P2{"self.execution != position_execution_flow::State::ReadyToSign &#124;&#124; !self.identity_checked<br/>crates/components/write-transaction/src/position_task.rs:1774"}
  B352["B352 execution position_execution_flow guard"]
  E0 --> P2
  P2 -- "yes" --> B352
  P3{"let Some(error) = self.clock_window_error(now)<br/>crates/components/write-transaction/src/position_task.rs:1778"}
  B353["B353 error clock_window_error guard"]
  E0 --> P3
  P3 -- "yes" --> B353
  P4{"self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?<br/>crates/components/write-transaction/src/position_task.rs:1780"}
  B354["B354 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B354
  P5{"!accepted<br/>crates/components/write-transaction/src/position_task.rs:1793"}
  B355["B355 accepted guard"]
  E0 --> P5
  P5 -- "yes" --> B355
  P6{"self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?<br/>crates/components/write-transaction/src/position_task.rs:1796"}
  B356["B356 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B356
  P7{"self.advance_execution(position_execution_flow::Event::ClaimAcquired, None)?<br/>crates/components/write-transaction/src/position_task.rs:1809"}
  B357["B357 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B357
  P8{"self.advance_confirmation(position_confirmation_flow::Event::Confirmed, None)?<br/>crates/components/write-transaction/src/position_task.rs:1810"}
  B358["B358 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B358
```

```mermaid
flowchart TD
  E0(["write-transaction::broadcast_accepted"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:1998"}
  B385["B385 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B385
  P2{"self.execution != position_execution_flow::State::Frozen<br/>crates/components/write-transaction/src/position_task.rs:1999"}
  B386["B386 execution position_execution_flow guard"]
  E0 --> P2
  P2 -- "yes" --> B386
  P3{"let Some(signature) = self.signature else<br/>crates/components/write-transaction/src/position_task.rs:2003"}
  B387["B387 missing value"]
  E0 --> P3
  P3 -- "yes" --> B387
  P4{"returned_signature != signature<br/>crates/components/write-transaction/src/position_task.rs:2006"}
  B388["B388 returned_signature signature guard"]
  E0 --> P4
  P4 -- "yes" --> B388
  P5{"self.advance_execution( position_execution_flow::Event::BroadcastSignatureMismatch, Some(error), )?<br/>crates/components/write-transaction/src/position_task.rs:2011"}
  B389["B389 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B389
  P6{"let Some(record) = self.original_record.as_ref() else<br/>crates/components/write-transaction/src/position_task.rs:2015"}
  B390["B390 missing value"]
  E0 --> P6
  P6 -- "yes" --> B390
  P7{"self.advance_execution(position_execution_flow::Event::BroadcastAccepted, None)?<br/>crates/components/write-transaction/src/position_task.rs:2032"}
  B391["B391 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B391
```

```mermaid
flowchart TD
  E0(["write-transaction::status_confirmed"])
  P1{"self.ensure_active()?<br/>crates/components/write-transaction/src/position_task.rs:2232"}
  B420["B420 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B420
  P2{"self.execution != position_execution_flow::State::Submitted<br/>crates/components/write-transaction/src/position_task.rs:2233"}
  B421["B421 execution position_execution_flow guard"]
  E0 --> P2
  P2 -- "yes" --> B421
  P3{"self.advance_execution(position_execution_flow::Event::StatusConfirmed, None)?<br/>crates/components/write-transaction/src/position_task.rs:2237"}
  B422["B422 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B422
  P4{"self.execution_digest_and_expiry()?<br/>crates/components/write-transaction/src/position_task.rs:2238"}
  B423["B423 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B423
```

```mermaid
flowchart TD
  E0(["write-transaction::advance"])
  P1{"confirmation_terminal(self.state)<br/>crates/components/write-transaction/src/write_task.rs:200"}
  B442["B442 confirmation_terminal guard"]
  E0 --> P1
  P1 -- "yes" --> B442
  P2{"ConfirmationEvent::IntentValid<br/>crates/components/write-transaction/src/write_task.rs:205"}
  B443["B443 IntentValid arm"]
  E0 --> P2
  P2 -- "yes" --> B443
  P3{"ConfirmationEvent::Rejected(code)<br/>crates/components/write-transaction/src/write_task.rs:206"}
  B444["B444 Rejected arm"]
  E0 --> P3
  P3 -- "yes" --> B444
  P4{"ConfirmationEvent::TargetReadFailed(code)<br/>crates/components/write-transaction/src/write_task.rs:207"}
  B445["B445 TargetReadFailed arm"]
  E0 --> P4
  P4 -- "yes" --> B445
  P5{"ConfirmationEvent::Confirmed(digest)<br/>crates/components/write-transaction/src/write_task.rs:210"}
  B446["B446 Confirmed arm"]
  E0 --> P5
  P5 -- "yes" --> B446
  P6{"self.confirmation_digest == Some(digest)<br/>crates/components/write-transaction/src/write_task.rs:211"}
  B447["B447 confirmation_digest digest guard"]
  E0 --> P6
  P6 -- "yes" --> B447
  P7{"!(self.confirmation_digest == Some(digest))<br/>crates/components/write-transaction/src/write_task.rs:213"}
  B448["B448 fallback branch"]
  E0 --> P7
  P7 -- "yes" --> B448
  P8{"ConfirmationEvent::Declined<br/>crates/components/write-transaction/src/write_task.rs:220"}
  B449["B449 Declined arm"]
  E0 --> P8
  P8 -- "yes" --> B449
  P9{"ConfirmationEvent::Expired<br/>crates/components/write-transaction/src/write_task.rs:221"}
  B450["B450 Expired arm"]
  E0 --> P9
  P9 -- "yes" --> B450
  P10{"ConfirmationEvent::DigestMismatch<br/>crates/components/write-transaction/src/write_task.rs:225"}
  B451["B451 DigestMismatch arm"]
  E0 --> P10
  P10 -- "yes" --> B451
  P11{"ConfirmationEvent::TargetMismatch<br/>crates/components/write-transaction/src/write_task.rs:229"}
  B452["B452 TargetMismatch arm"]
  E0 --> P11
  P11 -- "yes" --> B452
  P12{"ConfirmationEvent::StateChanged<br/>crates/components/write-transaction/src/write_task.rs:230"}
  B453["B453 StateChanged arm"]
  E0 --> P12
  P12 -- "yes" --> B453
  P13{"ConfirmationEvent::BoundsExceeded<br/>crates/components/write-transaction/src/write_task.rs:231"}
  B454["B454 BoundsExceeded arm"]
  E0 --> P13
  P13 -- "yes" --> B454
  P14{"ConfirmationEvent::PlanChangedWithinBounds<br/>crates/components/write-transaction/src/write_task.rs:235"}
  B455["B455 PlanChangedWithinBounds arm"]
  E0 --> P14
  P14 -- "yes" --> B455
  P15{"ConfirmationEvent::PlanChangedOutsideBounds<br/>crates/components/write-transaction/src/write_task.rs:238"}
  B456["B456 PlanChangedOutsideBounds arm"]
  E0 --> P15
  P15 -- "yes" --> B456
  P16{"let Some(next) = self.state.step(machine_event) else<br/>crates/components/write-transaction/src/write_task.rs:243"}
  B457["B457 missing value"]
  E0 --> P16
  P16 -- "yes" --> B457
  P17{"next == self.state &amp;&amp; !valid_self<br/>crates/components/write-transaction/src/write_task.rs:249"}
  B458["B458 next valid_self guard"]
  E0 --> P17
  P17 -- "yes" --> B458
  P18{"execution_terminal(self.state)<br/>crates/components/write-transaction/src/write_task.rs:376"}
  B459["B459 execution_terminal guard"]
  E0 --> P18
  P18 -- "yes" --> B459
  P19{"ExecutionEvent::PlanCompiled<br/>crates/components/write-transaction/src/write_task.rs:380"}
  B460["B460 PlanCompiled arm"]
  E0 --> P19
  P19 -- "yes" --> B460
  P20{"ExecutionEvent::CompileFailed(code)<br/>crates/components/write-transaction/src/write_task.rs:381"}
  B461["B461 CompileFailed arm"]
  E0 --> P20
  P20 -- "yes" --> B461
  P21{"ExecutionEvent::SimulationPassed<br/>crates/components/write-transaction/src/write_task.rs:385"}
  B462["B462 SimulationPassed arm"]
  E0 --> P21
  P21 -- "yes" --> B462
  P22{"ExecutionEvent::SimulationRejected(code)<br/>crates/components/write-transaction/src/write_task.rs:386"}
  B463["B463 SimulationRejected arm"]
  E0 --> P22
  P22 -- "yes" --> B463
  P23{"ExecutionEvent::SimulationChangedOutsideBounds<br/>crates/components/write-transaction/src/write_task.rs:390"}
  B464["B464 SimulationChangedOutsideBounds arm"]
  E0 --> P23
  P23 -- "yes" --> B464
  P24{"ExecutionEvent::IdentityMismatch<br/>crates/components/write-transaction/src/write_task.rs:394"}
  B465["B465 IdentityMismatch arm"]
  E0 --> P24
  P24 -- "yes" --> B465
  P25{"ExecutionEvent::SignatureReceived &#123; signature, signer_public_key, &#125;<br/>crates/components/write-transaction/src/write_task.rs:398"}
  B466["B466 SignatureReceived arm"]
  E0 --> P25
  P25 -- "yes" --> B466
  P26{"self.state != write_execution_flow::State::AwaitingSignature &#124;&#124; self.signed_once<br/>crates/components/write-transaction/src/write_task.rs:402"}
  B467["B467 write_execution_flow State guard"]
  E0 --> P26
  P26 -- "yes" --> B467
  P27{"signer_public_key != self.expected_signer<br/>crates/components/write-transaction/src/write_task.rs:406"}
  B468["B468 signer_public_key expected_signer guard"]
  E0 --> P27
  P27 -- "yes" --> B468
  P28{"!(signer_public_key != self.expected_signer)<br/>crates/components/write-transaction/src/write_task.rs:409"}
  B469["B469 fallback branch"]
  E0 --> P28
  P28 -- "yes" --> B469
  P29{"ExecutionEvent::SignerRejected(code)<br/>crates/components/write-transaction/src/write_task.rs:416"}
  B470["B470 SignerRejected arm"]
  E0 --> P29
  P29 -- "yes" --> B470
  P30{"ExecutionEvent::SignerUnavailable(code)<br/>crates/components/write-transaction/src/write_task.rs:420"}
  B471["B471 SignerUnavailable arm"]
  E0 --> P30
  P30 -- "yes" --> B471
  P31{"ExecutionEvent::SubmitAccepted(signature)<br/>crates/components/write-transaction/src/write_task.rs:424"}
  B472["B472 SubmitAccepted arm"]
  E0 --> P31
  P31 -- "yes" --> B472
  P32{"self.signature != Some(signature)<br/>crates/components/write-transaction/src/write_task.rs:425"}
  B473["B473 signature guard"]
  E0 --> P32
  P32 -- "yes" --> B473
  P33{"ExecutionEvent::SubmitRejected(code)<br/>crates/components/write-transaction/src/write_task.rs:432"}
  B474["B474 SubmitRejected arm"]
  E0 --> P33
  P33 -- "yes" --> B474
  P34{"ExecutionEvent::SubmitAmbiguous<br/>crates/components/write-transaction/src/write_task.rs:436"}
  B475["B475 SubmitAmbiguous arm"]
  E0 --> P34
  P34 -- "yes" --> B475
  P35{"ExecutionEvent::ExpiredBeforeBroadcast<br/>crates/components/write-transaction/src/write_task.rs:440"}
  B476["B476 ExpiredBeforeBroadcast arm"]
  E0 --> P35
  P35 -- "yes" --> B476
  P36{"ExecutionEvent::StatusConfirmed &#123; slot &#125;<br/>crates/components/write-transaction/src/write_task.rs:444"}
  B477["B477 StatusConfirmed arm"]
  E0 --> P36
  P36 -- "yes" --> B477
  P37{"ExecutionEvent::StatusFailed(code)<br/>crates/components/write-transaction/src/write_task.rs:449"}
  B478["B478 StatusFailed arm"]
  E0 --> P37
  P37 -- "yes" --> B478
  P38{"ExecutionEvent::StatusAbsent<br/>crates/components/write-transaction/src/write_task.rs:453"}
  B479["B479 StatusAbsent arm"]
  E0 --> P38
  P38 -- "yes" --> B479
  P39{"ExecutionEvent::PollTimeout<br/>crates/components/write-transaction/src/write_task.rs:454"}
  B480["B480 PollTimeout arm"]
  E0 --> P39
  P39 -- "yes" --> B480
  P40{"ExecutionEvent::DuplicateAccepted<br/>crates/components/write-transaction/src/write_task.rs:458"}
  B481["B481 DuplicateAccepted arm"]
  E0 --> P40
  P40 -- "yes" --> B481
  P41{"ExecutionEvent::ResendSameBytes<br/>crates/components/write-transaction/src/write_task.rs:459"}
  B482["B482 ResendSameBytes arm"]
  E0 --> P41
  P41 -- "yes" --> B482
  P42{"ExecutionEvent::ExpiredWithoutStatus<br/>crates/components/write-transaction/src/write_task.rs:460"}
  B483["B483 ExpiredWithoutStatus arm"]
  E0 --> P42
  P42 -- "yes" --> B483
  P43{"let Some(next) = self.state.step(machine_event) else<br/>crates/components/write-transaction/src/write_task.rs:465"}
  B484["B484 missing value"]
  E0 --> P43
  P43 -- "yes" --> B484
  P44{"next == self.state &amp;&amp; !valid_self_transition(self.state, machine_event)<br/>crates/components/write-transaction/src/write_task.rs:468"}
  B485["B485 next valid_self_transition guard"]
  E0 --> P44
  P44 -- "yes" --> B485
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B102, B103, B104, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B189, B190, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B410, B411, B412, B413, B414, B415, B416, B417, B418, B419, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433, B434, B435, B436, B437, B438, B439, B440, B441 -->

<!-- branch-map: {"version":1,"mode":"1f17d9122378354361f00873","ignored":["002dd14eb6e8bb325bfbeb0e","014d29c7aba58629b28102e5","01b3b695bf1df9b0f617fab4","020518284ca279a52af90115","0211824bffc9f083bef0c8b2","0243fad89011a9d91b21371d","03bb88899006245b14a2e2fb","03e32cc928be3817acf4e997","03fbf2e802123c61c42b2ac3","046947ea284bc1c29405207f","052ff9d78b19fc292bc40741","071872c87252ae985de5332e","0a81f380eff2da082c69dda7","0aa9f51e9b5ab8c181a824b3","0b7dc27eaf7bbcee010248b4","0c9e18f358c79d11f60ca7ad","0cb323b5dd137e4cce3d8801","0fe7814b8da21e31e2abb211","1219a865ed7c0e1a2361164e","12a17619c30556f9508c93f3","13587ef4e527c5cfeb1d0b7e","14280a8f452d233005f05e4b","1523c6065e10b97cae93565e","157d508d48605495ec8a17c4","18852562fb611f6ee7153479","1a01d35a1499e7119a1d8b61","1b4fdfec9a06b38086c60bb0","1bad73c808b7d89114d3f3b0","1be0106520b187a895709677","1c4f0288bd94503725140dfc","1ca35f4bf8e3976bb438fac5","1dbca2b4e319f28cccffed75","1e80b2d9404210a08899102a","1f23d80037064ea78db6d898","1f45e4e8118fe66dc751b2f4","1f518ae23958e97e427413ac","1fd70601e6624ab5c8c25e4c","1feccaae76616690b73ac3dc","200a17d038871560304070e6","214a8e83963a398e35257cd8","2296022f7fca7a3d7127bd68","23e52e3dd1b7988e68720827","24734f3de528b538932b9355","257054d49954ebe6dca3b89d","26abb0e46bf8b35a75f310b1","270c1d2128801e819d70f60f","2795f12cb0662921ecb25530","2925b1af2c3c60d73992e14a","2933f7af20def0a9808c40a5","2a335e6ca9a77b49b1a9040b","2a5a48878fe2e5d5682f33c5","2a7945caf96442996deaea66","2a80dc437456bba2e23c02c5","2aaa1d4b135680950e6655dd","2b03bc1d6b03d4bb989e08ab","2b0bad9fd39f8ff586bcb99b","2ca4cc9fb9daecbf121bd101","2cd8e7b1e8ac58f080579dda","2cf3adea0aae20c08c3f5fd1","2d7aa34924555ad250593d98","301c5cc46d944eb8a4e37c3e","30ba0aa34bd0157053f60f6f","31286d37950a0794d36d5ee2","3212e4c4fcdc92e39ef5f04d","32d5e78b6381a58d087f43ef","32f002fdb0675ba988b1a28a","332a54ff3ce30ee58cc2a921","3409702107d0bec99a975a12","345b01d2049f4c1471618c9b","35d686d0eec6fcb99f51832c","374274dd018bd43ca8ed4bac","37cc056729d9fef2a73ead90","3851c7063f159853de2b7183","3870c5703d2718ad04748cdb","3ad8349a9abf1399a5de19d2","3b7c4800c3534bb40cc894f0","3b83fc9c606a60ab86f7ee8b","3c4ad9efecff850a23cc7694","3c511a78b137791d1298e2f1","3e22101de68cfd85c74894aa","3f5e0d6e972e58f78d681343","3fb4b664d6ec1c37cb7029b3","410e6f715941d47aff2371b9","412dfa107623590df3eb06c8","42eaf49b9564aecb87a7d1e3","457e89c546553b52f0ea1f4a","47a12f298031bd3e84c4a13c","486533fe90286cf8ee1af0a4","486e800be28ef9907c09b41c","487ab1edddb1b44988c456a6","4a895c77b0a20858362d8718","4bb5472758594334a376796c","4d9bfd17baef0ff6b14ec1d3","4e44dd8279f46114a6b352dc","4f4ccce0a037a4231f9aa273","4f649b7ae9baf217ee887f10","4ff7b42c0c2bb02ec3b20772","5076424e1e1c338bc2d6b1fd","51a74bf5d940c56c786d66c0","53cc73590935abd883c88ff2","53eddbf5a59964d4ba427958","54413c611a32ae5c52a0b75d","562cdc684d3d551f9b5ad2d3","5650a40ae7caccd78db899f3","568a3c970e2d12a8c5acce6e","5724c4441a78ed7d1538470f","5725466762a9e1d6d529dada","57320419ba53f5a84b5dcd9f","57525121c114998eaa070dc5","58262197e5bb634f2ed0fb02","592faa417008c46391c282be","59906718bc93a2a78c7a5fa2","5a4fd4dc2d4efefc2531d94a","5b576aa741430eab5e39fbe2","5ba4e802e6fb91e0c5e21648","5d438ec2c6b2a2d41c5d98eb","5d906ab7682f4529350c3cb1","5dd78024ae49c952e744a399","5fe4d119442dc6d5fa281151","601065595ea7e56c2a4ad1bd","606ce51957dcbe55e196fd36","60a9ffaf9a23e1eae42681d3","610e778a6859cacdd5e3f5c9","645562668726b75da907add1","648e7222dc420f34a4d78e3c","65ea3912ef5abe740f8af3c9","667c3130f2166df3d0d3a43c","667ddda025ad20f9bec351b0","67d58abe61f6f7741c2f8f56","680e682e95e9e9dd839b6094","69dcee373f349c36eae27435","6b7ab8d5ddfc1c550aea8989","6b8609aeb1d3c2b87e54e814","6b86f13c7b5bea2caeecc900","6bc6b83caa7d21e02c094aa3","6bdb292e72cfa7051447422b","6dee9fad463048c20e109a66","6eb3e025556e9d89a5a0985c","6ebdc3cc7d14e2a239e1f73c","6f13efbd201c1f4abb9402c6","7154fbd8bae98abc900f7a46","73a8937ad4eac87bc94539ad","74b24f60ba825d9189c7fc5e","75254663e44d91e8ce4d1a00","75542e0063724006d94ce63d","759af93553faaa45be2a64b3","76c2b1c6fe666ae18c2853f7","7783bdc9c0d6a98787762e84","779d6b80f237576fa72ce429","77a465eb9fcc07b9943a198d","7943df161a79b03dbe8918dd","7a6c980cd24475688de02d01","7aa0812c3826a27d57f89f11","7ada41e0b8b5b732874392ef","7b88f13327be8a9cc59fc78b","7b8b24b2965a640b827e03ab","7c0b4f0c62403361f17dcd93","7cdfa3357c56788bc3b032c2","7d62bcc4681b66462d1ad5d4","7e6196c54653171e54347de7","7e649b6246e9f065bf93a203","8215b2339822728ef32e3da6","8317e498a5a3329a52b82f27","8406b8032cd8fa42e120952d","8413870a8b08adb5352360ed","841f33bc03af9bff75926ea4","844f95271395e8d9fcf702bb","84950f4a3456d76dbd628c43","84ad120502d566903521222d","84ea02604454da4ed2f55e17","84fd5a971544b948cafeb954","851d7e0515c27cbd433c0e36","8531e7104d25daf43c372dfc","8569c7ded2949747a93d6442","875f8e563fbde9d06b03c7fa","89942f08b363fbd273875cb1","8bf461f12be0487ec5fead75","8d0b3fc7449e848fecf976cf","8d48107d1d175b602806f07a","8d4a25627dd6e14e9bc9abbc","8dc5f9c83eb6ebc2cf9c3b4d","8dd6d39e18e4f363b6ccc8fb","8efbdbe67ab0fd283db0a944","8f1e49af59bc9c1a5a100612","8f1eb1b545928a006bc40f4b","8f5e113ff93921c5442d5707","9085e1d55d2188572b3ad9a2","909d2a1ee1dac7436111efcd","9160aa1c00591471ccea6b86","9261635bd97d62e42e0acefb","92f111c6593131a85631111a","9358be8cd4d091f7b3465695","9363512a751e7fcc8f07eaae","94f713c4307c29dac87896d4","96609c7f8965615e5e132a69","96eb3bef55df1acf63ebab9e","97e8fc694d12eedd17654397","992783191f3bff0861633227","9acbc08f86697371765a39b1","9b4e89af97c040d617252295","9b7f425301ea94ab7a196881","9bed65f2a8ce0412a5b3f01b","9d36bd3ffa3fd7c69f3b05ab","9db0737ad8fe5b6531fc3913","9fba3536a5b4afd32c95f2cd","a0452915329bc3b4172cdafd","a0cbc4d9b1ce26cbe7cf03ed","a1ad896221b0d9dbb4a28d10","a1ce7088164c2f9f994c8b4b","a22a2eda21da44d4d1fade9d","a2b1592dd5352690ea6a2cb7","a3c772999fe08c88911b8163","a5614b7f4328c9f2e5fb747b","a81b5f0ec5529948f044be95","a8ae88588e39ecd407012b9f","a8ff618899205612f3a22f7e","a9a7f002270f760948c3615b","a9cefe76c3bdf505768f3e99","ac811fca443ec41a6a01d097","b00e5c066175f755c5b55920","b09a70601739a475ac65d44c","b1e85e33c0fdee0ba1831f91","b373db79c406edc2d1dee774","b3d6bbb58d6b526978acc1cf","b4124108bdb89cdd85e2abfb","b47ab9eef18561dbfbcb80d7","b4c9cf43f6d2328972d8fd16","b4d48e0010b18706f2f6411b","b4fd632be0966a612e99cbf9","b5c28401fae9d8cf6d5379fb","b68aebb4cf4f0295a14956a6","b98d26c567e047612a83bb81","b9953b295cc697a420805408","ba5fc260a95efd6ed6c05464","ba97a28559a51d32e830fc3a","bb28ed30060f9980a84043ff","bb709dcfc3d17ff2bf1ecaf1","bbad59652cf60b61bb31f7b7","bc47d13fae5ad56b8ebf8a50","bddbeaa5004e4699b28e4732","bea50700a4cee40db1ef6c2e","c0abd38d185736bd85566a8a","c10e1431b98d10908f384d11","c15f53eecb7866638acf9cd6","c2542856bb979d17d4f5e1bf","c2823af34e78919563afb4ec","c36e4877df7b4977cf3169cc","c4e23865f5cd97f38aee977b","c4e44fc29efb64c268f6e55a","c513e09b97a9bdeea3a2e0c9","c55dd29802ed59e2bebfe254","c8457d774d795dccf9a95eb9","c8e825ddc17b7c3f9c16662c","c909995ebcfe493636844cc9","c9cf84904c390abe3a22fdf6","ca29d12c288a090fb78d724e","cacc8ba74787884b7d4b6679","cef9ab4084f28a8fa93cc052","d0601c4c1f133ed7e137346d","d0650c6ca284f8a0cb7b2b59","d1988e758c8b6bca8d4c90dc","d2e960103591116f5737a4ab","d39eddc4b755715ab5f73d5b","d467a83662373a6cd6617e04","d48771354d8569ec876d33ec","d49d3068d8d1e13115af5387","d4ac8ed310d6e37a134f6319","d4f419300a60780f42e015db","d657b723f8ce5de506576ed1","d7e4885c99cb33fece79e86f","d894dcef5acf4b5ee2e4b345","db731646f2b0396c06da00f5","dc681168144b272588247169","dd23ac9b3c1dc4e3d7cb58a6","df6843f726d993245c8867f2","df6caab6ee272711e8079c0a","df9f41fa80498d2c64cdf595","e05571773c5c4ac111ec7f11","e0b4259b13941ea7c636b404","e2e6d3e28801063c2f2511db","e379eb16545ed20280418a24","e3c9ce6e019ef79829c16797","e4cd0b5430bcf5882d350c61","e54c12c0e1dc213346da278c","e55c64f094e7a0f70cd6812c","e57505778413ad3dde71dcf1","e64d56709c05d4c3310bc44e","e810d2e4f0085d5b323ae283","e948c7fdc2088c5925e07c76","e9613c66bd7ddfe20fe43305","e9a9146c7fd55660be72e9d1","ea40fcd3589e26838a5aa642","eb2e214f9352c0a3cb2fd1b0","ebd3f045d44394e19cb1554d","ebe817db8d26843b669f6fe1","ec7b0e33b13b5ad7f3d99a1a","ed94729d4fabf4f4f62e5bc9","ee43da0d78bcaf61a1cd24ff","eef38b7c08736cd770d933ef","f363b74138904f34e8533ba9","f3c94ebb81829ebbe81c4353","f44106871379a67739ccdcbe","f4ec3997a5cc2e387adcbcf6","f59671a0af37728eadfef8f6","f6144d1390f173c593e2760a","f64e912a364b53dade7814cf","f836f54e2c9e379b102894c9","f84071ec38ddde3e5fba28c1","f849f5bc486e85f1ae572cef","fb434a665a81eccc047303bb","fb9d8b33270f73104a658e8e","fe355c551e797f959417836b","fe9054ebec3dd4d1c2de27ae"],"rows":{"B14":["dacdb197534ad669770ef717","60dbebbe36006c429b7e89b7"],"B15":["6184964adf7a5dc9f1de2327","19047ada9f1ee2be52ff83c9"],"B16":["dacdb197534ad669770ef717","fad353f80d1a3a0835a7ad6c"],"B17":["6184964adf7a5dc9f1de2327","0625d6adb978113e8e478ddf"],"B18":["dacdb197534ad669770ef717","9fd8dcd995243240fb8aac70"],"B19":["6184964adf7a5dc9f1de2327","698075b8ae7144ba06fdfb9a"],"B20":["6184964adf7a5dc9f1de2327","2bff230b0943e8c0912212d0"],"B21":["6184964adf7a5dc9f1de2327","efba3f0321563c294331fc50"],"B22":["6184964adf7a5dc9f1de2327","94f4eee53356e716e2e67034"],"B23":["dacdb197534ad669770ef717","8219aa2a5dc05a83a50baafb"],"B24":["6184964adf7a5dc9f1de2327","389175a305b399e86b302677"],"B60":["4c09509e2ae281d792a1bf19","40a96d892cf780bf6c6177e4"],"B61":["ab13a44224f80041f2eb3511","9aaae264a660eee304ba7ddb"],"B62":["4c09509e2ae281d792a1bf19","9e989bf30b5564eae39c06c2"],"B63":["ab13a44224f80041f2eb3511","232cdc32e51614aae9d78a52"],"B64":["4c09509e2ae281d792a1bf19","cf4d161e0532b5a322be4fe1"],"B65":["4c09509e2ae281d792a1bf19","b544f5158ab2e62633e0856e"],"B66":["ab13a44224f80041f2eb3511","0a15982e08e061d3495e5a90"],"B67":["4c09509e2ae281d792a1bf19","d358fd83ddfd07f4b92e983f"],"B68":["ab13a44224f80041f2eb3511","06112481fb65fb0c4606b475"],"B69":["4c09509e2ae281d792a1bf19","4acecf99e19e0299fdbfd0d8"],"B70":["4c09509e2ae281d792a1bf19","955277b291fbe15766b59d98"],"B88":["d0de199e1a7805109b9e009b","646c701f2b45da43ca2919f0"],"B89":["d0de199e1a7805109b9e009b","967bca1417c7cde86cd2c572"],"B90":["d0de199e1a7805109b9e009b","aca5a31f2c2f636cc4fb1f69"],"B91":["d0de199e1a7805109b9e009b","312c6fa85a73681dad66221d"],"B92":["bfb0c69229db477ffd51605d","784df650a1922c12ca282e2d"],"B93":["d0de199e1a7805109b9e009b","abf896ed35dd0481c0e20174"],"B94":["d0de199e1a7805109b9e009b","fd77802b3640d350c4cb86e7"],"B95":["bfb0c69229db477ffd51605d","db5d274b200c6c18ef93c7f3"],"B96":["d0de199e1a7805109b9e009b","d86efd306a77343a70ec9353"],"B97":["bfb0c69229db477ffd51605d","6418c5bde4d431dc64f4815e"],"B98":["d0de199e1a7805109b9e009b","c0629950f970c596a681ce78"],"B99":["bfb0c69229db477ffd51605d","74cc39a83b7329265c168a98"],"B100":["d0de199e1a7805109b9e009b","186699683d740bb2a15c95bf"],"B101":["d0de199e1a7805109b9e009b","78014d7f8245ce0e3290b6f7"],"B105":["4147a0d19c6f0e6195ca173d","7c7d445e0bf1434271e38888"],"B106":["4147a0d19c6f0e6195ca173d","d8ce55778597f27a3ae465f1"],"B107":["4147a0d19c6f0e6195ca173d","611a9dfcad53abedbe04d082"],"B108":["4147a0d19c6f0e6195ca173d","f168f47ef9e2d53e5a78ebd4"],"B109":["4147a0d19c6f0e6195ca173d","303897050c7d57dd796dcc5d"],"B110":["4147a0d19c6f0e6195ca173d","6004e20c18d6a0f7b1a3b3dd"],"B111":["3db75db6de4e189ff18bc5af","a1f7d165f0eb0d98dbbe1941"],"B112":["4147a0d19c6f0e6195ca173d","fc894a57f0c4b80bf63c2f03"],"B113":["3db75db6de4e189ff18bc5af","b2b842f8e6fbbeee9f086f94"],"B114":["4147a0d19c6f0e6195ca173d","42e72b01b5a2bc0ad5838b05"],"B115":["3db75db6de4e189ff18bc5af","cbff1cd7273e7a538436445e"],"B116":["4147a0d19c6f0e6195ca173d","d8fa70bd68a62c6f0e368625"],"B117":["3db75db6de4e189ff18bc5af","574c4e335c4589814bc07f5d"],"B118":["4147a0d19c6f0e6195ca173d","d77848136def8556668ea7dc"],"B119":["3db75db6de4e189ff18bc5af","adb9557d9650dab4075ed501"],"B120":["4147a0d19c6f0e6195ca173d","233f057852639bbda552063a"],"B121":["3db75db6de4e189ff18bc5af","70724d6f629f642f82a6256a"],"B122":["4147a0d19c6f0e6195ca173d","a1a151d4994d1bde6255e913"],"B123":["4147a0d19c6f0e6195ca173d","9221837339cc46e46aac4d01"],"B124":["093fd4a3f3803bfb02e24c8e","5855d28682208383c6830838"],"B178":["798151a99a24e7bf0f5541f3","515df5470724070a6cd06dcf"],"B179":["4041255f2d07bfc28087756c","9bcd4830f7b7367474e6b7b3"],"B180":["4041255f2d07bfc28087756c","1daa2138aae4638de9402e87"],"B181":["798151a99a24e7bf0f5541f3","6625359b0bdedb51d657ebec"],"B182":["4041255f2d07bfc28087756c","cf302e50dddb14f2ae97ccf1"],"B183":["798151a99a24e7bf0f5541f3","e655087cae0b06a171c5aa1f"],"B184":["798151a99a24e7bf0f5541f3","38543d1541825f22f314edfb"],"B185":["cd21d7b9ed7196ae10d1a65e","daed3259d047ce32003fc6da"],"B186":["cd21d7b9ed7196ae10d1a65e","375869a3c98f4cef78985932"],"B187":["798151a99a24e7bf0f5541f3","271afb9d21e871e142d1aa70"],"B188":["cd21d7b9ed7196ae10d1a65e","972611050edc05aa401e64c2"],"B191":["d569477d256cef1e9ab771e3","515df5470724070a6cd06dcf"],"B192":["173cb189fa000f27688a275f","f8c1d3d63daf40ffc8952215"],"B193":["7277d83526297d6e9018ecc0","7057fd2f4b8acdda5e8f848a"],"B194":["173cb189fa000f27688a275f","a270cf2f2b9968d9f27a734b"],"B195":["173cb189fa000f27688a275f","0f32c24fbd6cf5c594c4442a"],"B196":["d569477d256cef1e9ab771e3","700ae7bcee857f9af7d2bdcb"],"B197":["7277d83526297d6e9018ecc0","5a26b46f0aa88c493294a29e"],"B198":["173cb189fa000f27688a275f","1fdb95f73d2d1cf38e83dfe3"],"B199":["173cb189fa000f27688a275f","ca6e2902a14d874198773679"],"B200":["d569477d256cef1e9ab771e3","5f51a1bed7f4891c782c982f"],"B201":["d569477d256cef1e9ab771e3","b29444206c8cb09796957c0d"],"B202":["173cb189fa000f27688a275f","5dc1500812d986dfd730558d"],"B203":["d569477d256cef1e9ab771e3","b087972506984ea35968bf1b"],"B204":["d569477d256cef1e9ab771e3","0e838fba50fe6447b92b4dd2"],"B205":["d569477d256cef1e9ab771e3","f8fc69f0d059c4ed3adac68a"],"B206":["7277d83526297d6e9018ecc0","5f9b3610f03a5aeaceb15af3"],"B235":["f5fd9c60ff79eb40ef3fc6ae","515df5470724070a6cd06dcf"],"B236":["42f6f75b16f5fe071a067d2a","69949ec00a6fa1276aaaaf54"],"B237":["22189b1134f9cf2e78542a20","dbf2f03585ee0909992a0c7e"],"B238":["42f6f75b16f5fe071a067d2a","1c4453b95cb5bb4d388f5306"],"B239":["f5fd9c60ff79eb40ef3fc6ae","9422e237fb8dd76209810506"],"B240":["42f6f75b16f5fe071a067d2a","1c3c640ef7ad2f91a94722bf"],"B241":["f5fd9c60ff79eb40ef3fc6ae","a001e7d6681fa8194ea784d0"],"B242":["f5fd9c60ff79eb40ef3fc6ae","9a539443dd3539506ba76222"],"B243":["66a965bae1fcb192cb654f94","867c51da424312dc4ab56511"],"B244":["66a965bae1fcb192cb654f94","a3f1393d3aaa3b35459d8634"],"B245":["f5fd9c60ff79eb40ef3fc6ae","efe07844c0b4fea7448e18a6"],"B246":["66a965bae1fcb192cb654f94","00210e3c2c43aed2f6b7a616"],"B247":["66a965bae1fcb192cb654f94","223ea0a40a74a29ce53433cf"],"B248":["f5fd9c60ff79eb40ef3fc6ae","16e6c17e2f5808b09e20d7a1"],"B249":["f5fd9c60ff79eb40ef3fc6ae","5ccd5499aec11fe492ba8566"],"B282":["35289240a0c217ec6fbfeda8","515df5470724070a6cd06dcf"],"B283":["bf53dae1087706973fa5f26d","6697191c364d02c410d8e8a7"],"B284":["35289240a0c217ec6fbfeda8","5121b1b77e424604e48c6219"],"B285":["35289240a0c217ec6fbfeda8","8322776039c41b062e3b12a3"],"B286":["bf53dae1087706973fa5f26d","030d29796a08fa8677733e93"],"B287":["35289240a0c217ec6fbfeda8","4deff8d722fda892c991b68f"],"B288":["35289240a0c217ec6fbfeda8","1bc1a501bc945d7bb2ec0ad4"],"B289":["e5ee1f24198fb0a9744ce36d","9317437c3fd3c8e44cdc5013"],"B290":["e5ee1f24198fb0a9744ce36d","2e582811b648bdfa31dc3386"],"B291":["35289240a0c217ec6fbfeda8","2c8af3379abeb356acb84ac7"],"B292":["35289240a0c217ec6fbfeda8","c7423d2c8061655b13305fa5"],"B351":["ff5851276e3297111f7bdc85","515df5470724070a6cd06dcf"],"B352":["1cf6ba7b13c618b69f610441","7e548af6b7bd30aba1517e4b"],"B353":["1cf6ba7b13c618b69f610441","ecb521ea47f482c0c664eb35"],"B354":["ff5851276e3297111f7bdc85","0cfd5326560300dc9adf85ce"],"B355":["1cf6ba7b13c618b69f610441","7f8d8887295ab4daf4eb6f54"],"B356":["ff5851276e3297111f7bdc85","bd4bd117bf7fe69bd4877de4"],"B357":["ff5851276e3297111f7bdc85","adabacc8a8972b630330ce87"],"B358":["ff5851276e3297111f7bdc85","8456104a0b19ac9796bb6805"],"B385":["c51563f37188acfd2da1538f","515df5470724070a6cd06dcf"],"B386":["0178997e8df61f64ef6d33da","b9f9a28748319c2c6e7c469a"],"B387":["856527a360d31c833ec8ce8d","e9ec6d1f484a42c261b17bd1"],"B388":["0178997e8df61f64ef6d33da","6b8e7687d75f8e52384e85aa"],"B389":["c51563f37188acfd2da1538f","ead5b96a15a35c3d7060f1dc"],"B390":["856527a360d31c833ec8ce8d","53487c649bcbe3d883818918"],"B391":["c51563f37188acfd2da1538f","8a9d20f7ed0adfc1aea4869a"],"B420":["433f6a2af11ea49d0c1e299a","515df5470724070a6cd06dcf"],"B421":["b4b9c0b32ebbcf06680594ac","978768c9aaa0077096bd32b6"],"B422":["433f6a2af11ea49d0c1e299a","7cf754603da8540f14f00337"],"B423":["433f6a2af11ea49d0c1e299a","1c71d357576563454765d410"],"B442":["faaf08ff0f34b7832938f34f","e317090a55a7b5fd07692ee1"],"B443":["d8ce363852d7400f20c2524a","46d818ddecb1b619c5429a91"],"B444":["d8ce363852d7400f20c2524a","bd1c2850e42ef6fc372fcea2"],"B445":["d8ce363852d7400f20c2524a","974bd20a82f85c3668495520"],"B446":["d8ce363852d7400f20c2524a","54deeb0d3a900182854ba609"],"B447":["faaf08ff0f34b7832938f34f","b7688f95d04593789778e258"],"B448":["6b18a111ad37d7eac6352f40","571bda6efd19f1a715e1bfd7"],"B449":["d8ce363852d7400f20c2524a","6386ffbb188ae49443532d11"],"B450":["d8ce363852d7400f20c2524a","14471de5390fb711efeed161"],"B451":["d8ce363852d7400f20c2524a","8fb492ea1505a189dd0960e2"],"B452":["d8ce363852d7400f20c2524a","de367f9911703b71436bfd57"],"B453":["d8ce363852d7400f20c2524a","ab14f319b2060b3c50b7512a"],"B454":["d8ce363852d7400f20c2524a","c0af6c9459b440e0d602dfc2"],"B455":["d8ce363852d7400f20c2524a","44e86404f0b77e1b18289ba3"],"B456":["d8ce363852d7400f20c2524a","6b91b026b1aed446c8053882"],"B457":["b6e7f41b954206af89be0a59","3351e5392b6643d6990402ae"],"B458":["faaf08ff0f34b7832938f34f","789d035846c614e4b733c118"],"B459":["b04a1d232f5491a767618779","5c0a4b0ee99df79faf26fefb"],"B460":["1ed2c01ed2c4a65146d1827c","82f7ae81fb602e5a93432b51"],"B461":["1ed2c01ed2c4a65146d1827c","e1562875e0acd8b9e523143b"],"B462":["1ed2c01ed2c4a65146d1827c","aa0fa78f89ecd098d6913232"],"B463":["1ed2c01ed2c4a65146d1827c","2b29fef4eb1e8e8d17100254"],"B464":["1ed2c01ed2c4a65146d1827c","2bf9565f7b5bcad3528bb236"],"B465":["1ed2c01ed2c4a65146d1827c","6cb5e237224d7de0d8590ee3"],"B466":["1ed2c01ed2c4a65146d1827c","1e0f575b45d51ce316dc36bb"],"B467":["b04a1d232f5491a767618779","5ab73694255b5c37e0651db6"],"B468":["b04a1d232f5491a767618779","2b2640af834d3cd693ca4ca4"],"B469":["1dddf696516687fbc56378d5","2d0543621f9b1735cfc8946f"],"B470":["1ed2c01ed2c4a65146d1827c","fe47b3309c1e3b38dd421128"],"B471":["1ed2c01ed2c4a65146d1827c","dd2ec0886ae70c5b48d0b05a"],"B472":["1ed2c01ed2c4a65146d1827c","b04e206de70146e9ef59f755"],"B473":["b04a1d232f5491a767618779","56a711709418e2d5025666d6"],"B474":["1ed2c01ed2c4a65146d1827c","3c071b0e61076505263a0fc1"],"B475":["1ed2c01ed2c4a65146d1827c","d7ed379bf4fe8f61d10f2010"],"B476":["1ed2c01ed2c4a65146d1827c","e74013c3c20da7163d0e1b27"],"B477":["1ed2c01ed2c4a65146d1827c","9df3dd451af99d1c213c9095"],"B478":["1ed2c01ed2c4a65146d1827c","fa7296c9815553f3496904e9"],"B479":["1ed2c01ed2c4a65146d1827c","b2bd7aa7b4037968a43685bc"],"B480":["1ed2c01ed2c4a65146d1827c","351e51afef84d641b1a6ff8b"],"B481":["1ed2c01ed2c4a65146d1827c","d011d762c5bb89034a787b38"],"B482":["1ed2c01ed2c4a65146d1827c","91bf82ce806765e77877e9cb"],"B483":["1ed2c01ed2c4a65146d1827c","5df2c4f2b19d557d243d7f46"],"B484":["ef16b0316fe5ddaa126c492a","2605a5a037bf6496834805f3"],"B485":["b04a1d232f5491a767618779","166bad69dd46a156df75d212"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
