# scope

`kamino-agent-plugin-scope` is the read-only stateless Scope OraclePrices decode plugin: reads a specified entry index of a single `OraclePrices` account, verifies owner, length 28,712 bytes, discriminator `598076dd0648b492`, feed identity, and exact coverage, and outputs checked price facts (`OracleFacts`) and the `SimulationOnly` usage ceiling. Depends only on `kernel` and `data`; contains no clock, network, signing, or persistence.

## Entries and contracts

- Public contract: `DecodeScopePricesTask`, `scope_decode_flow` (`machine!` in `src/task.rs`, states Accepted→CheckingFeed→DecodingEntry→Sealing→Decoded/InvalidRequest/Incomplete/WrongFeed/UnsupportedFormat/MissingPrice/InvalidData); private `decode.rs`/`layout.rs` implement `run_decode`, exact coverage, and entry reads.
- Only the single-segment spot/TWAP shapes verified by this repository are supported; multi-segment, Switchboard, mixed sources on the same reserve, or unverified feeds always fail closed. Price freshness comes only from the Clock in the same final batch B.
- The scanner does not expand this repository's `machine!`; tables list observable branches of `run_decode` and layout decoding (feed identity, length, discriminator, missing entry, invalid value/timestamp, coverage mismatch).

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | Ok arm | value matches `Ok(failure)`; arm yields `failure` | `Ok(failure)` | `crates/plugins/scope/src/decode.rs:35` | a value like `Ok(failure)` | impure ; partial: helper cloned |
| `B02` | Err arm | value matches `Err(_)`; arm yields `OracleDecodeFailure::new(reason, None, None) .unwrap_or_else(\|_\| unreachable!("failure without feed…` | `Err(_)` | `crates/plugins/scope/src/decode.rs:36` | a value like `Err(_)` | impure ; partial: helper cloned |
| `B03` | network Network guard | when `input.network() != Network::MainnetBeta \|\| input.batch_slot().get() == 0 \|\| input.feeds().is_empty()` holds; caller receives `false` | `input.network() != Network::MainnetBeta         \|\| input.batch_slot().get() == 0         \|\| input.feeds().is_empty()` | `crates/plugins/scope/src/decode.rs:43` | input with `input.network() != Network::MainnetBeta \|\| input.batch_slot…` true | impure ; partial: helper batch_slot |
| `B04` | expected_feeds insert guard | when `!expected_feeds.insert(feed.expected_address().as_str().to_string()) \|\| !actual_feeds.insert(feed.a…` holds; caller receives `false` | `!expected_feeds.insert(feed.expected_address().as_str().to_string())             \|\| !actual_feeds.insert(feed.actual_address().as_str().to_string())` | `crates/plugins/scope/src/decode.rs:52` | input with `!expected_feeds.insert(feed.expected_address().as_str().to_…` true | impure ; partial: external read feed |
| `B05` | indices is_empty guard | when `indices.is_empty() \|\| indices.len() > SCOPE_PRICE_ENTRY_COUNT` holds; caller receives `false` | `indices.is_empty() \|\| indices.len() > SCOPE_PRICE_ENTRY_COUNT` | `crates/plugins/scope/src/decode.rs:58` | input with `indices.is_empty() \|\| indices.len() > SCOPE_PRICE_ENTRY_COU…` true | impure ; partial: external read SCOPE_PRICE_ENTRY_COUNT |
| `B06` | pair guard | when `pair[0] >= pair[1]` holds; caller receives `false` | `pair[0] >= pair[1]` | `crates/plugins/scope/src/decode.rs:62` | input with `pair[0] >= pair[1]` true | impure ; partial: external read pair |
| `B07` | propagate error | when `layout::read_entry(feed.data(), index.get()) .ok_or(OracleDecodeFailureReason::MissingPrice)?` fails; the error from `layout::read_entry(feed.data(), index.get()) .ok_or(OracleD…` is propagated | `layout::read_entry(feed.data(), index.get())         .ok_or(OracleDecodeFailureReason::MissingPrice)?` | `crates/plugins/scope/src/decode.rs:75` | dependency returns Err for `layout::read_entry(feed.data(), index.get()) .ok_or(OracleDecodeFailu…` | impure ; partial: helper data |
| `B08` | raw value guard | when `raw.value == 0 \|\| raw.unix_timestamp == 0 \|\| raw.last_updated_slot > batch_slot.get()` holds; caller receives `Err(OracleDecodeFailureReason::InvalidData)` | `raw.value == 0 \|\| raw.unix_timestamp == 0 \|\| raw.last_updated_slot > batch_slot.get()` | `crates/plugins/scope/src/decode.rs:77` | input with `raw.value == 0 \|\| raw.unix_timestamp == 0 \|\| raw.last_updat…` true | pure |
| `B09` | facts len guard | when `facts.len() != expected_total` holds; caller receives `false` | `facts.len() != expected_total` | `crates/plugins/scope/src/decode.rs:95` | input with `facts.len() != expected_total` true | pure |
| `B10` | actual insert guard | when `!actual.insert((fact.feed().as_str().to_string(), fact.index().get()))` holds; caller receives `false` | `!actual.insert((fact.feed().as_str().to_string(), fact.index().get()))` | `crates/plugins/scope/src/decode.rs:106` | input with `!actual.insert((fact.feed().as_str().to_string(), fact.inde…` true | impure ; partial: external read fact |
| `B11` | request_is_valid guard | when `!request_is_valid(input)` holds; caller receives `failure(OracleDecodeFailureReason::InvalidRequest, None, None)` | `!request_is_valid(input)` | `crates/plugins/scope/src/decode.rs:118` | input with `!request_is_valid(input)` true | impure ; partial: helper request_is_valid |
| `B12` | CheckingFeed arm | value matches `State::CheckingFeed`; arm updates: state = step(state, Event::HeaderValid) | `State::CheckingFeed` | `crates/plugins/scope/src/decode.rs:134` | a value like `State::CheckingFeed` | pure |
| `B13` | missing value | when `let Some(feed) = input.feeds().get(feed_position) else` does not match; caller receives `failure(OracleDecodeFailureReason::Incomplete, None, None)` | `let Some(feed) = input.feeds().get(feed_position) else` | `crates/plugins/scope/src/decode.rs:135` | input missing `let Some(feed) = input.feeds().get(feed_position) else` | impure ; partial: helper feeds |
| `B14` | Valid arm | value matches `HeaderCheck::Valid`; arm updates: state = step(state, Event::HeaderValid) | `HeaderCheck::Valid` | `crates/plugins/scope/src/decode.rs:140` | a value like `HeaderCheck::Valid` | impure ; partial: external read feed |
| `B15` | MissingBytes arm | value matches `HeaderCheck::MissingBytes`; caller receives `failure( OracleDecodeFailureReason::Incomplete, Some(expected), None, )` | `HeaderCheck::MissingBytes` | `crates/plugins/scope/src/decode.rs:145` | a value like `HeaderCheck::MissingBytes` | impure ; partial: external read feed |
| `B16` | IdentityMismatch arm | value matches `HeaderCheck::IdentityMismatch`; caller receives `failure(OracleDecodeFailureReason::WrongFeed, Some(expected), None)` | `HeaderCheck::IdentityMismatch` | `crates/plugins/scope/src/decode.rs:154` | a value like `HeaderCheck::IdentityMismatch` | impure ; partial: external read feed |
| `B17` | UnsupportedLayout arm | value matches `HeaderCheck::UnsupportedLayout`; caller receives `failure( OracleDecodeFailureReason::UnsupportedFormat, Some(expected), None, )` | `HeaderCheck::UnsupportedLayout` | `crates/plugins/scope/src/decode.rs:159` | a value like `HeaderCheck::UnsupportedLayout` | impure ; partial: external read feed |
| `B18` | MalformedHeader arm | value matches `HeaderCheck::MalformedHeader`; caller receives `failure( OracleDecodeFailureReason::InvalidData, Some(expected), None, )` | `HeaderCheck::MalformedHeader` | `crates/plugins/scope/src/decode.rs:168` | a value like `HeaderCheck::MalformedHeader` | impure ; partial: external read feed |
| `B19` | DecodingEntry arm | value matches `State::DecodingEntry`; arm updates: remaining = remaining.checked_sub(1).unwrap_or_else(\|\| { unreachable!("successful entry r… | `State::DecodingEntry` | `crates/plugins/scope/src/decode.rs:179` | a value like `State::DecodingEntry` | pure |
| `B20` | missing value | when `let Some(index) = feed.indices().get(entry_position).copied() else` does not match; caller receives `failure(OracleDecodeFailureReason::Incomplete, Some(expected), None)` | `let Some(index) = feed.indices().get(entry_position).copied() else` | `crates/plugins/scope/src/decode.rs:182` | input missing `let Some(index) = feed.indices().get(entry_position).copied…` | impure ; partial: helper copied |
| `B21` | usize from guard | when `usize::from(index.get()) >= SCOPE_PRICE_ENTRY_COUNT` holds; caller receives `failure( OracleDecodeFailureReason::InvalidRequest, Some(expected), Some(index), )` | `usize::from(index.get()) >= SCOPE_PRICE_ENTRY_COUNT` | `crates/plugins/scope/src/decode.rs:185` | input with `usize::from(index.get()) >= SCOPE_PRICE_ENTRY_COUNT` true | impure ; partial: external read SCOPE_PRICE_ENTRY_COUNT,index |
| `B22` | layout read_entry guard | when `layout::read_entry(feed.data(), index.get()).is_none()` holds; caller receives `failure( OracleDecodeFailureReason::MissingPrice, Some(expected), Some(index), )` | `layout::read_entry(feed.data(), index.get()).is_none()` | `crates/plugins/scope/src/decode.rs:194` | input with `layout::read_entry(feed.data(), index.get()).is_none()` true | impure ; partial: external read index |
| `B23` | Ok arm | value matches `Ok(fact)`; arm yields `fact` | `Ok(fact)` | `crates/plugins/scope/src/decode.rs:204` | a value like `Ok(fact)` | impure ; partial: external read index |
| `B24` | Err arm | value matches `Err(reason)`; caller receives `failure(reason, Some(expected), Some(index))` | `Err(reason)` | `crates/plugins/scope/src/decode.rs:205` | a value like `Err(reason)` | impure ; partial: external read index |
| `B25` | entry_position feed guard | when `entry_position < feed.indices().len()` holds; state updates: state = step(state, Event::MoreEntries) | `entry_position < feed.indices().len()` | `crates/plugins/scope/src/decode.rs:219` | input with `entry_position < feed.indices().len()` true | impure ; partial: helper indices |
| `B26` | else-if guard | when earlier guards are false and `feed_position + 1 < input.feeds().len()` holds; state updates: state = step(state, Event::FeedFinished) | `feed_position + 1 < input.feeds().len()` | `crates/plugins/scope/src/decode.rs:222` | input with `feed_position + 1 < input.feeds().len()` true | impure ; partial: helper feeds |
| `B27` | fallback branch | when no earlier guard holds; state updates: state = step(state, Event::AllFinished) | `!(feed_position + 1 < input.feeds().len())` | `crates/plugins/scope/src/decode.rs:227` | input that matches none of the earlier predicates | impure ; partial: helper feeds |
| `B28` | Sealing arm | value matches `State::Sealing`; caller receives `failure(OracleDecodeFailureReason::Incomplete, None, None)` | `State::Sealing` | `crates/plugins/scope/src/decode.rs:232` | a value like `State::Sealing` | pure |
| `B29` | remaining exact_coverage guard | when `remaining != 0 \|\| !exact_coverage(input, &facts)` holds; caller receives `failure(OracleDecodeFailureReason::Incomplete, None, None)` | `remaining != 0 \|\| !exact_coverage(input, &facts)` | `crates/plugins/scope/src/decode.rs:233` | input with `remaining != 0 \|\| !exact_coverage(input, &facts)` true | impure ; partial: helper exact_coverage |
| `B30` | Ok arm | value matches `Ok(facts)`; arm yields `facts` | `Ok(facts)` | `crates/plugins/scope/src/decode.rs:244` | a value like `Ok(facts)` | impure ; partial: helper batch_slot |
| `B31` | Err arm | value matches `Err(_)`; caller receives `failure(OracleDecodeFailureReason::Incomplete, None, None)` | `Err(_)` | `crates/plugins/scope/src/decode.rs:245` | a value like `Err(_)` | impure ; partial: helper batch_slot |
| `B32` | InvalidData arm | value matches `State::Accepted \| State::Decoded \| State::InvalidRequest \| State::Incomplete \| State::Wro…`; panics via unreachable | `State::Accepted             \| State::Decoded             \| State::InvalidRequest             \| State::Incomplete             \| State::WrongFeed             \| State::UnsupportedFormat             \| State::MissingPrice             \| State::InvalidData` | `crates/plugins/scope/src/decode.rs:255` | a value like `State::Accepted \| State::Decoded \| State::InvalidRequest \| …` | pure |
| `B33` | feed expected_address guard | when `feed.expected_address() != feed.actual_address() \|\| feed.owner().as_str() != SCOPE_ORACLE_OWNER \|\| …` holds; caller receives `HeaderCheck::IdentityMismatch` | `feed.expected_address() != feed.actual_address()         \|\| feed.owner().as_str() != SCOPE_ORACLE_OWNER         \|\| feed.executable()` | `crates/plugins/scope/src/layout.rs:33` | input with `feed.expected_address() != feed.actual_address() \|\| feed.ow…` true | impure ; partial: external read SCOPE_ORACLE_OWNER |
| `B34` | data len guard | when `data.len() < SCOPE_PRICES_ACCOUNT_BYTES` holds; caller receives `HeaderCheck::MissingBytes` | `data.len() < SCOPE_PRICES_ACCOUNT_BYTES` | `crates/plugins/scope/src/layout.rs:40` | input with `data.len() < SCOPE_PRICES_ACCOUNT_BYTES` true | impure ; partial: external read SCOPE_PRICES_ACCOUNT_BYTES |
| `B35` | data len guard | when `data.len() > SCOPE_PRICES_ACCOUNT_BYTES` holds; caller receives `HeaderCheck::UnsupportedLayout` | `data.len() > SCOPE_PRICES_ACCOUNT_BYTES` | `crates/plugins/scope/src/layout.rs:43` | input with `data.len() > SCOPE_PRICES_ACCOUNT_BYTES` true | impure ; partial: external read SCOPE_PRICES_ACCOUNT_BYTES |
| `B36` | data SCOPE_PRICES_DISCRIMINATOR guard | when `data[..8] != SCOPE_PRICES_DISCRIMINATOR` holds; caller receives `HeaderCheck::MalformedHeader` | `data[..8] != SCOPE_PRICES_DISCRIMINATOR` | `crates/plugins/scope/src/layout.rs:46` | input with `data[..8] != SCOPE_PRICES_DISCRIMINATOR` true | impure ; partial: external read SCOPE_PRICES_DISCRIMINATOR |
| `B37` | index SCOPE_PRICE_ENTRY_COUNT guard | when `index >= SCOPE_PRICE_ENTRY_COUNT` holds; caller receives `None` | `index >= SCOPE_PRICE_ENTRY_COUNT` | `crates/plugins/scope/src/layout.rs:53` | input with `index >= SCOPE_PRICE_ENTRY_COUNT` true | impure ; partial: external read SCOPE_PRICE_ENTRY_COUNT |
| `B38` | propagate error | when `bytes.get(start..start + 8)?` fails; the error from `bytes.get(start..start + 8)` is propagated | `bytes.get(start..start + 8)?` | `crates/plugins/scope/src/layout.rs:60` | dependency returns Err for `bytes.get(start..start + 8)?` | pure |
| `B39` | propagate error | when `entry_offset(usize::from(index))?` fails; the error from `entry_offset(usize::from(index))` is propagated | `entry_offset(usize::from(index))?` | `crates/plugins/scope/src/layout.rs:68` | dependency returns Err for `entry_offset(usize::from(index))?` | impure ; partial: helper entry_offset |
| `B40` | data get guard | when `data.get(offset..offset + 32).is_none()` holds; caller receives `None` | `data.get(offset..offset + 32).is_none()` | `crates/plugins/scope/src/layout.rs:69` | input with `data.get(offset..offset + 32).is_none()` true | pure |
| `B41` | propagate error | when `read_u64_le(data, offset)?` fails; the error from `read_u64_le(data, offset)` is propagated | `read_u64_le(data, offset)?` | `crates/plugins/scope/src/layout.rs:73` | dependency returns Err for `read_u64_le(data, offset)?` | impure ; partial: helper read_u64_le |
| `B42` | propagate error | when `read_u64_le(data, offset + 8)?` fails; the error from `read_u64_le(data, offset + 8)` is propagated | `read_u64_le(data, offset + 8)?` | `crates/plugins/scope/src/layout.rs:74` | dependency returns Err for `read_u64_le(data, offset + 8)?` | impure ; partial: helper read_u64_le |
| `B43` | propagate error | when `read_u64_le(data, offset + 16)?` fails; the error from `read_u64_le(data, offset + 16)` is propagated | `read_u64_le(data, offset + 16)?` | `crates/plugins/scope/src/layout.rs:75` | dependency returns Err for `read_u64_le(data, offset + 16)?` | impure ; partial: helper read_u64_le |
| `B44` | propagate error | when `read_u64_le(data, offset + 24)?` fails; the error from `read_u64_le(data, offset + 24)` is propagated | `read_u64_le(data, offset + 24)?` | `crates/plugins/scope/src/layout.rs:76` | dependency returns Err for `read_u64_le(data, offset + 24)?` | impure ; partial: helper read_u64_le |

## Selection paths

```mermaid
flowchart TD
  E0(["scope::failure"])
  P1{"Ok(failure)<br/>crates/plugins/scope/src/decode.rs:35"}
  B01["B01 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"Err(_)<br/>crates/plugins/scope/src/decode.rs:36"}
  B02["B02 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B02
```

```mermaid
flowchart TD
  E0(["scope::request_is_valid"])
  P1{"input.network() != Network::MainnetBeta &#124;&#124; input.batch_slot().get() == 0 &#124;&#124; input.feeds().is_empty()<br/>crates/plugins/scope/src/decode.rs:43"}
  B03["B03 network Network guard"]
  E0 --> P1
  P1 -- "yes" --> B03
  P2{"!expected_feeds.insert(feed.expected_address().as_str().to_string()) &#124;&#124; !actual_feeds.insert(feed.actual_address().as_str().to_string())<br/>crates/plugins/scope/src/decode.rs:52"}
  B04["B04 expected_feeds insert guard"]
  E0 --> P2
  P2 -- "yes" --> B04
  P3{"indices.is_empty() &#124;&#124; indices.len() &gt; SCOPE_PRICE_ENTRY_COUNT<br/>crates/plugins/scope/src/decode.rs:58"}
  B05["B05 indices is_empty guard"]
  E0 --> P3
  P3 -- "yes" --> B05
  P4{"pair&#91;0&#93; &gt;= pair&#91;1&#93;<br/>crates/plugins/scope/src/decode.rs:62"}
  B06["B06 pair guard"]
  E0 --> P4
  P4 -- "yes" --> B06
```

```mermaid
flowchart TD
  E0(["scope::read_and_validate_entry"])
  P1{"layout::read_entry(feed.data(), index.get()) .ok_or(OracleDecodeFailureReason::MissingPrice)?<br/>crates/plugins/scope/src/decode.rs:75"}
  B07["B07 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B07
  P2{"raw.value == 0 &#124;&#124; raw.unix_timestamp == 0 &#124;&#124; raw.last_updated_slot &gt; batch_slot.get()<br/>crates/plugins/scope/src/decode.rs:77"}
  B08["B08 raw value guard"]
  E0 --> P2
  P2 -- "yes" --> B08
```

```mermaid
flowchart TD
  E0(["scope::exact_coverage"])
  P1{"facts.len() != expected_total<br/>crates/plugins/scope/src/decode.rs:95"}
  B09["B09 facts len guard"]
  E0 --> P1
  P1 -- "yes" --> B09
  P2{"!actual.insert((fact.feed().as_str().to_string(), fact.index().get()))<br/>crates/plugins/scope/src/decode.rs:106"}
  B10["B10 actual insert guard"]
  E0 --> P2
  P2 -- "yes" --> B10
```

```mermaid
flowchart TD
  E0(["scope::run_decode"])
  P1{"!request_is_valid(input)<br/>crates/plugins/scope/src/decode.rs:118"}
  B11["B11 request_is_valid guard"]
  E0 --> P1
  P1 -- "yes" --> B11
  P2{"State::CheckingFeed<br/>crates/plugins/scope/src/decode.rs:134"}
  B12["B12 CheckingFeed arm"]
  E0 --> P2
  P2 -- "yes" --> B12
  P3{"let Some(feed) = input.feeds().get(feed_position) else<br/>crates/plugins/scope/src/decode.rs:135"}
  B13["B13 missing value"]
  E0 --> P3
  P3 -- "yes" --> B13
  P4{"HeaderCheck::Valid<br/>crates/plugins/scope/src/decode.rs:140"}
  B14["B14 Valid arm"]
  E0 --> P4
  P4 -- "yes" --> B14
  P5{"HeaderCheck::MissingBytes<br/>crates/plugins/scope/src/decode.rs:145"}
  B15["B15 MissingBytes arm"]
  E0 --> P5
  P5 -- "yes" --> B15
  P6{"HeaderCheck::IdentityMismatch<br/>crates/plugins/scope/src/decode.rs:154"}
  B16["B16 IdentityMismatch arm"]
  E0 --> P6
  P6 -- "yes" --> B16
  P7{"HeaderCheck::UnsupportedLayout<br/>crates/plugins/scope/src/decode.rs:159"}
  B17["B17 UnsupportedLayout arm"]
  E0 --> P7
  P7 -- "yes" --> B17
  P8{"HeaderCheck::MalformedHeader<br/>crates/plugins/scope/src/decode.rs:168"}
  B18["B18 MalformedHeader arm"]
  E0 --> P8
  P8 -- "yes" --> B18
  P9{"State::DecodingEntry<br/>crates/plugins/scope/src/decode.rs:179"}
  B19["B19 DecodingEntry arm"]
  E0 --> P9
  P9 -- "yes" --> B19
  P10{"let Some(index) = feed.indices().get(entry_position).copied() else<br/>crates/plugins/scope/src/decode.rs:182"}
  B20["B20 missing value"]
  E0 --> P10
  P10 -- "yes" --> B20
  P11{"usize::from(index.get()) &gt;= SCOPE_PRICE_ENTRY_COUNT<br/>crates/plugins/scope/src/decode.rs:185"}
  B21["B21 usize from guard"]
  E0 --> P11
  P11 -- "yes" --> B21
  P12{"layout::read_entry(feed.data(), index.get()).is_none()<br/>crates/plugins/scope/src/decode.rs:194"}
  B22["B22 layout read_entry guard"]
  E0 --> P12
  P12 -- "yes" --> B22
  P13{"Ok(fact)<br/>crates/plugins/scope/src/decode.rs:204"}
  B23["B23 Ok arm"]
  E0 --> P13
  P13 -- "yes" --> B23
  P14{"Err(reason)<br/>crates/plugins/scope/src/decode.rs:205"}
  B24["B24 Err arm"]
  E0 --> P14
  P14 -- "yes" --> B24
  P15{"entry_position &lt; feed.indices().len()<br/>crates/plugins/scope/src/decode.rs:219"}
  B25["B25 entry_position feed guard"]
  E0 --> P15
  P15 -- "yes" --> B25
  P16{"feed_position + 1 &lt; input.feeds().len()<br/>crates/plugins/scope/src/decode.rs:222"}
  B26["B26 else-if guard"]
  E0 --> P16
  P16 -- "yes" --> B26
  P17{"!(feed_position + 1 &lt; input.feeds().len())<br/>crates/plugins/scope/src/decode.rs:227"}
  B27["B27 fallback branch"]
  E0 --> P17
  P17 -- "yes" --> B27
  P18{"State::Sealing<br/>crates/plugins/scope/src/decode.rs:232"}
  B28["B28 Sealing arm"]
  E0 --> P18
  P18 -- "yes" --> B28
  P19{"remaining != 0 &#124;&#124; !exact_coverage(input, &amp;facts)<br/>crates/plugins/scope/src/decode.rs:233"}
  B29["B29 remaining exact_coverage guard"]
  E0 --> P19
  P19 -- "yes" --> B29
  P20{"Ok(facts)<br/>crates/plugins/scope/src/decode.rs:244"}
  B30["B30 Ok arm"]
  E0 --> P20
  P20 -- "yes" --> B30
  P21{"Err(_)<br/>crates/plugins/scope/src/decode.rs:245"}
  B31["B31 Err arm"]
  E0 --> P21
  P21 -- "yes" --> B31
  P22{"State::Accepted &#124; State::Decoded &#124; State::InvalidRequest &#124; State::Incomplete &#124; State::WrongFeed &#124; State::UnsupportedFormat &#124; State::MissingPrice &#124; State::InvalidData<br/>crates/plugins/scope/src/decode.rs:255"}
  B32["B32 InvalidData arm"]
  E0 --> P22
  P22 -- "yes" --> B32
```

```mermaid
flowchart TD
  E0(["scope::check_header"])
  P1{"feed.expected_address() != feed.actual_address() &#124;&#124; feed.owner().as_str() != SCOPE_ORACLE_OWNER &#124;&#124; feed.executable()<br/>crates/plugins/scope/src/layout.rs:33"}
  B33["B33 feed expected_address guard"]
  E0 --> P1
  P1 -- "yes" --> B33
  P2{"data.len() &lt; SCOPE_PRICES_ACCOUNT_BYTES<br/>crates/plugins/scope/src/layout.rs:40"}
  B34["B34 data len guard"]
  E0 --> P2
  P2 -- "yes" --> B34
  P3{"data.len() &gt; SCOPE_PRICES_ACCOUNT_BYTES<br/>crates/plugins/scope/src/layout.rs:43"}
  B35["B35 data len guard"]
  E0 --> P3
  P3 -- "yes" --> B35
  P4{"data&#91;..8&#93; != SCOPE_PRICES_DISCRIMINATOR<br/>crates/plugins/scope/src/layout.rs:46"}
  B36["B36 data SCOPE_PRICES_DISCRIMINATOR guard"]
  E0 --> P4
  P4 -- "yes" --> B36
```

```mermaid
flowchart TD
  E0(["scope::entry_offset"])
  P1{"index &gt;= SCOPE_PRICE_ENTRY_COUNT<br/>crates/plugins/scope/src/layout.rs:53"}
  B37["B37 index SCOPE_PRICE_ENTRY_COUNT guard"]
  E0 --> P1
  P1 -- "yes" --> B37
```

```mermaid
flowchart TD
  E0(["scope::read_u64_le"])
  P1{"bytes.get(start..start + 8)?<br/>crates/plugins/scope/src/layout.rs:60"}
  B38["B38 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B38
```

```mermaid
flowchart TD
  E0(["scope::read_entry"])
  P1{"entry_offset(usize::from(index))?<br/>crates/plugins/scope/src/layout.rs:68"}
  B39["B39 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B39
  P2{"data.get(offset..offset + 32).is_none()<br/>crates/plugins/scope/src/layout.rs:69"}
  B40["B40 data get guard"]
  E0 --> P2
  P2 -- "yes" --> B40
  P3{"read_u64_le(data, offset)?<br/>crates/plugins/scope/src/layout.rs:73"}
  B41["B41 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B41
  P4{"read_u64_le(data, offset + 8)?<br/>crates/plugins/scope/src/layout.rs:74"}
  B42["B42 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B42
  P5{"read_u64_le(data, offset + 16)?<br/>crates/plugins/scope/src/layout.rs:75"}
  B43["B43 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B43
  P6{"read_u64_le(data, offset + 24)?<br/>crates/plugins/scope/src/layout.rs:76"}
  B44["B44 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B44
```

<!-- branch-map: {"version":1,"mode":"1c178e338dea8fcaecc81ef8","ignored":[],"rows":{"B01":["9a268670532ca04f450eae87","92410e02efa8ae508c6bf0a7"],"B02":["9a268670532ca04f450eae87","f8fe3cd788e09219fad3b9c4"],"B03":["e90cf906b5fce31a7d26cdbb","3a1a5eb4ac922713ae365dfa"],"B04":["e90cf906b5fce31a7d26cdbb","031c281a00872af5a7541144"],"B05":["e90cf906b5fce31a7d26cdbb","5cbdfc0226987b34db115802"],"B06":["e90cf906b5fce31a7d26cdbb","049b2cc633996399fa271e95"],"B07":["be1b7ff01de8468c2912118a","66823f3c2a982661687406a4"],"B08":["5d41d6cc8cb22ff2c40dc36c","89baf5088bfeb898cb5e5d61"],"B09":["071bdd843904639857e68f30","e722907005da6bc94ab5975f"],"B10":["071bdd843904639857e68f30","e0865c1dd86bc84464df36f6"],"B11":["37eea850f4035fec131ec3bf","af40be3e508047606fc40776"],"B12":["591b4baa6a802210089667a4","85fd61818ea2fbf5561157cf"],"B13":["530ed0f62524dfde481826f1","99cd1d2a18d67bad641f0b5a"],"B14":["591b4baa6a802210089667a4","32d56c427de776631d9727bb"],"B15":["591b4baa6a802210089667a4","80350f97d7081d9cb01b9ca8"],"B16":["591b4baa6a802210089667a4","0ded8e47cca1be3bfa4596b3"],"B17":["591b4baa6a802210089667a4","94fcfd84bcdb0645e7029fbb"],"B18":["591b4baa6a802210089667a4","9ef14393e8028bdd24391c0c"],"B19":["591b4baa6a802210089667a4","df1899e5db96cdf66edb6b94"],"B20":["530ed0f62524dfde481826f1","baaadfced1fb9fe1dd2b337d"],"B21":["37eea850f4035fec131ec3bf","99d73a7aac9b5b0e693f8af3"],"B22":["37eea850f4035fec131ec3bf","9a911da547706543b168a9c7"],"B23":["591b4baa6a802210089667a4","8909f6c899438245e78a80c4"],"B24":["591b4baa6a802210089667a4","38074ad7f5d741f8e043fa13"],"B25":["37eea850f4035fec131ec3bf","0afb47540956d1bd06e54895"],"B26":["e64d9287b5be20c86b13a51f","a33bc7b5ac99326146052ff2"],"B27":["23e4650417e2cf6afbe60e18","f35504cd59e6e1ed1cb8ed4c"],"B28":["591b4baa6a802210089667a4","49b766e7ac4102ec1a5e2472"],"B29":["37eea850f4035fec131ec3bf","70ffb55f031199de48f829da"],"B30":["591b4baa6a802210089667a4","99c6ddc10952d8ecb5a93d49"],"B31":["591b4baa6a802210089667a4","4c693638e8b54f20e7c2b37b"],"B32":["591b4baa6a802210089667a4","30e41d5bcc5802eeb6b5b62b"],"B33":["a45e6f5ce9b295b59641ccfa","745fc6b64e1b41f84b9a0c32"],"B34":["a45e6f5ce9b295b59641ccfa","b8bd7ce1a7a2736f29c53e89"],"B35":["a45e6f5ce9b295b59641ccfa","91c05d2085e405ba1994e058"],"B36":["a45e6f5ce9b295b59641ccfa","a25cd2e3948ba7d6b72f62ac"],"B37":["0c4bd548e71662b21dfeae8b","2bade81440fbde5b2c13f37c"],"B38":["403edbc1e5e7f09544337a2b","ed7214f6c22a063aff2ff106"],"B39":["4e1d26202b9bc8c0d4638867","fbc8ba14bdb38e177160ea04"],"B40":["ccc015077b22eb5d7bbd1987","2c65489eba95b638fa75b953"],"B41":["4e1d26202b9bc8c0d4638867","665aa7a21c9d0872437d5b1d"],"B42":["4e1d26202b9bc8c0d4638867","47c511b87a690f9327af02b4"],"B43":["4e1d26202b9bc8c0d4638867","be3009ce780175fa0473ce79"],"B44":["4e1d26202b9bc8c0d4638867","de149ab815a20b6385c0b327"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
