//! Report projection into one text rendering and one parseable JSON document.
//!
//! Both projections read exactly one [`Report`] and derive every amount, field
//! state and warning from that report. Exact decimals remain decimal strings;
//! ratio display multiplies by 100 exactly once, and missing values never turn
//! into numeric zero.

use uniclaviger_data::contracts::{OutputMode, OutputRequest, ProcessResult, RenderedOutput};
use uniclaviger_data::shapes::*;

use super::task::{OutputProjectionOutcome, advance_projection, output_projection_flow};

mod write;
pub use write::{WritePreviewProjectionTask, WriteReportProjectionTask};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Output projection task declared as a state machine.
pub struct OutputProjectionTask;

impl OutputProjectionTask {
    pub fn run(request: OutputRequest) -> OutputProjectionOutcome {
        let mut flow = advance_projection(
            output_projection_flow::State::Accepted,
            output_projection_flow::Event::Begin,
        );
        let mode = request.mode;
        let content = match mode {
            OutputMode::Text => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderText);
                render_report_text(&request.report, &request.read_only_purpose)
            }
            OutputMode::Json => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderJson);
                render_report_json(&request.report)
            }
        };
        OutputProjectionOutcome::new(
            flow,
            ProcessResult::Completed(RenderedOutput { mode, content }),
        )
    }
}

/// Project one sealed report into the requested mode. The report is the only
/// input; the returned content is pure and does not touch any I/O stream.
#[cfg(test)]
fn project_output(request: OutputRequest) -> ProcessResult<RenderedOutput> {
    OutputProjectionTask::run(request).result
}

// ---------------------------------------------------------------------------
// Shared labels and exact display helpers
// ---------------------------------------------------------------------------

fn snake_case_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn enum_label<T: std::fmt::Debug>(value: &T) -> String {
    snake_case_name(&format!("{value:?}"))
}

fn status_label(status: Completeness) -> &'static str {
    match status {
        Completeness::Complete => "complete",
        Completeness::Partial => "partial",
        Completeness::Error => "error",
    }
}

fn command_label(command: CommandKind) -> String {
    enum_label(&command)
}

fn binding_state_label(binding: &Binding) -> String {
    match &binding.state {
        BindingState::Unbound => "unbound".to_string(),
        BindingState::Bound(_) => "bound".to_string(),
        BindingState::Cleared => "cleared".to_string(),
    }
}

fn source_origin_label(origin: SourceOrigin) -> String {
    enum_label(&origin)
}

fn direction_label(direction: Direction) -> &'static str {
    direction.as_str()
}

fn section_label(section: PortfolioSection) -> &'static str {
    section.as_str()
}

fn group_label(group: PageGroup) -> String {
    enum_label(&group)
}

fn unit_label(unit: &Unit) -> String {
    match unit {
        Unit::TokenAmount(decimals) => format!("token_amount/{decimals}"),
        Unit::Usd => "usd".to_string(),
        Unit::Ratio => "ratio".to_string(),
        Unit::Percent => "percent".to_string(),
        Unit::Count => "count".to_string(),
        Unit::Boolean => "boolean".to_string(),
        Unit::Text => "text".to_string(),
        Unit::Identifier => "identifier".to_string(),
        Unit::Slot => "slot".to_string(),
        Unit::Timestamp => "timestamp".to_string(),
        Unit::UnixMilliseconds => "unix_milliseconds".to_string(),
    }
}

/// Format an exact decimal as UTC ISO-8601 with millisecond precision.
fn format_timestamp(timestamp: Timestamp) -> String {
    let millis = timestamp.as_millis();
    let days = millis.div_euclid(MILLIS_PER_DAY);
    let millis_of_day = millis.rem_euclid(MILLIS_PER_DAY);
    let second_of_day = millis_of_day / MILLIS_PER_SECOND;
    let millis_part = millis_of_day % MILLIS_PER_SECOND;
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis_part:03}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// Multiply an exact decimal string by 100 without floating point.
fn multiply_decimal_by_100(raw: &str) -> String {
    let (negative, body) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let mut parts = body.split('.');
    let integer = parts.next().unwrap_or("");
    let fraction = parts.next().unwrap_or("");
    let digits = format!("{integer}{fraction}");
    let point = integer.len() + 2;
    let mut combined = digits;
    if combined.len() < point {
        combined.extend(std::iter::repeat_n('0', point - combined.len()));
    }
    let mut integer_part = combined[..point].to_string();
    let mut fraction_part = combined[point..].to_string();
    while integer_part.len() > 1 && integer_part.starts_with('0') {
        integer_part.remove(0);
    }
    while fraction_part.ends_with('0') {
        fraction_part.pop();
    }
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&integer_part);
    if !fraction_part.is_empty() {
        out.push('.');
        out.push_str(&fraction_part);
    }
    out
}

fn display_decimal(decimal: &ExactDecimal, unit: &Unit) -> String {
    match unit {
        Unit::Ratio => format!("{}%", multiply_decimal_by_100(decimal.as_str())),
        Unit::Percent => format!("{}%", decimal.as_str()),
        Unit::Usd => format!("{} USD", decimal.as_str()),
        _ => decimal.as_str().to_string(),
    }
}

fn display_value(value: &ObservationValue, unit: &Unit) -> String {
    match value {
        ObservationValue::Decimal(decimal) => display_decimal(decimal, unit),
        ObservationValue::Boolean(flag) => flag.to_string(),
        ObservationValue::Text(text) => text.clone(),
        ObservationValue::Null => "null (source returned null)".to_string(),
        ObservationValue::Missing(reason) => {
            format!("missing ({})", enum_label(reason))
        }
    }
}

fn format_slot(slot: Option<Slot>) -> String {
    slot.map(|slot| slot.get().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn format_slot_range(range: Option<SlotRange>) -> String {
    match range {
        None => "unavailable".to_string(),
        Some(range) => match (range.min, range.max) {
            (Some(min), Some(max)) if min == max => min.get().to_string(),
            (Some(min), Some(max)) => format!("{}..={}", min.get(), max.get()),
            (Some(min), None) => format!("from {}", min.get()),
            (None, Some(max)) => format!("up to {}", max.get()),
            (None, None) => "unavailable".to_string(),
        },
    }
}

// ---------------------------------------------------------------------------
// Text projection
// ---------------------------------------------------------------------------

/// Scope identity to project: the frozen target scope wins when a target is
/// present; otherwise the report-level scope carries the identity for binding
/// and error reports that have no target.
fn effective_scope(report: &Report) -> Option<&Scope> {
    report
        .target
        .as_ref()
        .map(|target| &target.scope)
        .or(report.scope.as_ref())
}

fn is_query_report(report: &Report) -> bool {
    matches!(report.command, CommandKind::Query)
}

/// Render one report as text. Query wording only claims "no positions" for a
/// complete query with zero positions; binding commands project only binding
/// action/result wording and never query completeness or position wording.
fn render_report_text(report: &Report, read_only_purpose: &str) -> String {
    let mut out = String::new();
    push_line(
        &mut out,
        &format!("Command: {}", command_label(report.command)),
    );
    push_line(
        &mut out,
        &format!(
            "Binding: {} (revision {})",
            binding_state_label(&report.binding),
            report.binding.revision
        ),
    );
    match report.binding.wallet() {
        Some(wallet) => push_line(&mut out, &format!("Wallet: {wallet}")),
        None => push_line(&mut out, "Wallet: none"),
    }
    if let Some(scope) = effective_scope(report) {
        push_line(&mut out, &format!("Network: {}", scope.network));
        push_line(&mut out, &format!("Configuration: {}", scope.config_id.0));
    }
    if let Some(target) = &report.target {
        push_line(
            &mut out,
            &format!(
                "Query wallet: {} (binding revision {})",
                target.wallet, target.binding_revision
            ),
        );
        push_line(&mut out, &format!("Request: {}", target.request_id.0));
        push_line(
            &mut out,
            &format!(
                "Read started at: {}",
                format_timestamp(target.read_started_at)
            ),
        );
        push_line(
            &mut out,
            &format!("Page version: {}", target.page_version.0),
        );
    }
    push_line(
        &mut out,
        &format!("Observed at: {}", format_timestamp(report.observed_at)),
    );
    if is_query_report(report) {
        push_line(
            &mut out,
            &format!("Slot range: {}", format_slot_range(report.slot_range)),
        );
        push_line(
            &mut out,
            &format!("Scope version: {}", report.scope_version.as_str()),
        );
    }
    push_line(&mut out, &format!("Read-only: {read_only_purpose}"));
    push_line(&mut out, &format!("Status: {}", status_line(report)));
    push_line(&mut out, &status_summary(report));

    if is_query_report(report) {
        render_coverage_text(&mut out, report);

        if !report.groups.is_empty() {
            push_line(&mut out, "Groups:");
            for group in &report.groups {
                let count = match group.position_count {
                    Some(count) => count.to_string(),
                    None => "unknown".to_string(),
                };
                push_line(
                    &mut out,
                    &format!(
                        "  Group {} [{}] (positions: {})",
                        group.label,
                        group_label(group.group),
                        count
                    ),
                );
            }
        }

        let records: Vec<&PositionRecord> = if !report.positions.is_empty() {
            report.positions.iter().collect()
        } else {
            report
                .groups
                .iter()
                .flat_map(|group| group.records.iter())
                .collect()
        };
        if records.is_empty() {
            match (report.status, report.proven_empty_scope) {
                (Completeness::Complete, true) => {
                    push_line(&mut out, "Positions: none (the verified scope is empty).");
                }
                (Completeness::Complete, false) => {
                    push_line(&mut out, "Positions: none reported in this sealed result.");
                }
                (Completeness::Partial, _) => {
                    push_line(
                        &mut out,
                        "Positions: none confirmed in the examined scope; coverage is incomplete.",
                    );
                }
                (Completeness::Error, _) => {
                    push_line(&mut out, "Positions: unavailable in this error result.");
                }
            }
        } else {
            push_line(&mut out, "Positions:");
            for record in records {
                render_record_text(&mut out, record);
            }
        }
    }

    push_line(&mut out, "Issues:");
    if report.issues.is_empty() {
        push_line(&mut out, "  none");
    } else {
        for issue in &report.issues {
            render_issue_text(&mut out, issue, "  ");
        }
    }

    out
}

fn status_line(report: &Report) -> String {
    if is_query_report(report) {
        return status_label(report.status).to_string();
    }
    let state = binding_state_label(&report.binding);
    match report.status {
        Completeness::Complete => format!("binding {state}"),
        Completeness::Partial => format!("binding {state} (action unfinished)"),
        Completeness::Error => format!("binding {state} (action failed)"),
    }
}

fn query_status_summary(report: &Report) -> String {
    match report.status {
        Completeness::Complete if report.proven_empty_scope => {
            "Result: complete — no positions found in the verified scope.".to_string()
        }
        Completeness::Complete => format!(
            "Result: complete — {} position record(s) listed.",
            report.positions.len()
        ),
        Completeness::Partial => {
            "Result: partial — coverage is incomplete; listed positions are known facts and other positions may be missing. Retry after resolving the issues below.".to_string()
        }
        Completeness::Error => {
            "Result: error — positions could not be determined; do not treat this as an empty result or as no debt. Retry after resolving the issues below.".to_string()
        }
    }
}

fn binding_state_phrase(binding: &Binding) -> String {
    match &binding.state {
        BindingState::Bound(wallet) => format!(
            "public address {wallet} remains bound as the read-only query target for this configuration"
        ),
        BindingState::Unbound => {
            "no wallet is bound; the read-only query target for this configuration is unset"
                .to_string()
        }
        BindingState::Cleared => {
            "the local binding is cleared; no wallet is bound as the read-only query target for this configuration"
                .to_string()
        }
    }
}

fn binding_action_label(command: CommandKind) -> &'static str {
    match command {
        CommandKind::Bind => "bind",
        CommandKind::Rebind => "rebind",
        CommandKind::ViewBinding => "view binding",
        CommandKind::Unbind => "unbind",
        CommandKind::Query => "query",
    }
}

fn binding_status_summary(report: &Report) -> String {
    const NOTICE: &str = "binding does not prove ownership or grant signing authority.";
    let state_phrase = binding_state_phrase(&report.binding);
    let action = binding_action_label(report.command);
    match report.status {
        Completeness::Partial => format!(
            "Result: {action} unfinished — {state_phrase}; retry after resolving the issues below; {NOTICE}"
        ),
        Completeness::Error => format!(
            "Result: {action} failed — {state_phrase}; resolve the issues below before retrying; {NOTICE}"
        ),
        Completeness::Complete => match report.command {
            CommandKind::Bind => match &report.binding.state {
                BindingState::Bound(wallet) => format!(
                    "Result: bound — public address {wallet} is saved as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Unbound => format!(
                    "Result: not bound — no wallet is saved as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Cleared => format!(
                    "Result: not bound — the local binding is cleared and no wallet is saved as the read-only query target for this configuration; {NOTICE}"
                ),
            },
            CommandKind::Rebind => match &report.binding.state {
                BindingState::Bound(wallet) => format!(
                    "Result: rebound — public address {wallet} is saved as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Unbound => format!(
                    "Result: not rebound — no wallet is saved as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Cleared => format!(
                    "Result: not rebound — the local binding is cleared and no wallet is saved as the read-only query target for this configuration; {NOTICE}"
                ),
            },
            CommandKind::ViewBinding => match &report.binding.state {
                BindingState::Bound(wallet) => format!(
                    "Result: viewed — public address {wallet} is bound as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Unbound => format!(
                    "Result: viewed — no wallet is bound; the read-only query target for this configuration is unset; {NOTICE}"
                ),
                BindingState::Cleared => format!(
                    "Result: viewed — the local binding is cleared; no wallet is bound as the read-only query target for this configuration; {NOTICE}"
                ),
            },
            CommandKind::Unbind => match &report.binding.state {
                BindingState::Cleared => format!(
                    "Result: unbound — the local binding is cleared; no wallet is bound as the read-only query target for this configuration; {NOTICE}"
                ),
                BindingState::Unbound => format!(
                    "Result: unbound — no wallet is bound; the read-only query target for this configuration is unset; {NOTICE}"
                ),
                BindingState::Bound(wallet) => format!(
                    "Result: still bound — public address {wallet} remains bound as the read-only query target for this configuration; {NOTICE}"
                ),
            },
            CommandKind::Query => query_status_summary(report),
        },
    }
}

fn status_summary(report: &Report) -> String {
    match report.command {
        CommandKind::Query => query_status_summary(report),
        CommandKind::Bind
        | CommandKind::Rebind
        | CommandKind::ViewBinding
        | CommandKind::Unbind => binding_status_summary(report),
    }
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

fn render_coverage_text(out: &mut String, report: &Report) {
    push_line(out, "Coverage:");
    if report.coverage.sections.is_empty() {
        push_line(out, "  sections: none recorded");
    } else {
        for section in &report.coverage.sections {
            let indexed = match section.indexed {
                Some(true) => "true",
                Some(false) => "false",
                None => "unknown",
            };
            push_line(
                out,
                &format!(
                    "  section {}: outcome={}, indexed={}, appliedSlot={}, minSlot={}, streamHeld={}, readAt={}",
                    section_label(section.section),
                    enum_label(&section.outcome),
                    indexed,
                    format_slot(section.applied_slot),
                    format_slot(section.min_slot),
                    section.stream_held,
                    format_timestamp(section.read_at)
                ),
            );
            if let Some(issue) = &section.issue {
                render_issue_text(out, issue, "    ");
            }
        }
    }
    if !report.coverage.accounts.is_empty() {
        push_line(out, "  accounts:");
        for account in &report.coverage.accounts {
            push_line(
                out,
                &format!(
                    "    obligation={} market={} programOwner={} walletOwner={} layout={} programOwnerVerified={} walletOwnerVerified={} marketVerified={} layoutSupported={} slot={} observedAt={} source={}:{}",
                    account.obligation.as_str(),
                    account.market.0,
                    account.program_owner.as_str(),
                    account.wallet_owner.as_str(),
                    account.layout,
                    account.program_owner_verified,
                    account.wallet_owner_verified,
                    account.market_verified,
                    account.layout_supported,
                    format_slot(account.slot),
                    format_timestamp(account.observed_at),
                    source_origin_label(account.source.origin),
                    account.source.locator
                ),
            );
        }
    }
    if !report.coverage.conflicts.is_empty() {
        push_line(out, "  conflicts:");
        for conflict in &report.coverage.conflicts {
            push_line(
                out,
                &format!(
                    "    key={} field={} reason={} first={} second={}",
                    describe_key(&conflict.key),
                    conflict.field.as_str(),
                    conflict.reason,
                    describe_observation(&conflict.first),
                    describe_observation(&conflict.second)
                ),
            );
        }
    }
}

fn describe_subject(subject: &PositionSubject) -> String {
    match subject {
        PositionSubject::Obligation(locator) => format!(
            "obligation market={} account={}",
            locator.market.0, locator.obligation.0
        ),
        PositionSubject::Vault(locator) => format!(
            "vault vault={} productLabel={}",
            locator.vault.0,
            locator.product_label.as_deref().unwrap_or("unknown")
        ),
        PositionSubject::Strategy(locator) => format!(
            "strategy strategy={} shareMint={}",
            locator.strategy.0, locator.share_mint.0
        ),
        PositionSubject::Stake(locator) => format!(
            "stake farm={} mint={} subAccount={}",
            locator.farm.0,
            locator.mint.0,
            locator
                .sub_account
                .as_ref()
                .map(|id| id.0.as_str())
                .unwrap_or("unknown")
        ),
        PositionSubject::WithdrawTicket(locator) => format!(
            "withdraw_ticket ticket={} reserve={} vault={}",
            locator.ticket.0,
            locator
                .reserve
                .as_ref()
                .map(|id| id.0.as_str())
                .unwrap_or("null"),
            locator
                .vault
                .as_ref()
                .map(|id| id.0.as_str())
                .unwrap_or("null")
        ),
        PositionSubject::UnknownProduct(locator) => format!(
            "unknown_product name={} id={}",
            locator.product_name, locator.product_id.0
        ),
    }
}

fn describe_key(key: &PositionKey) -> String {
    format!(
        "network={} wallet={} kind={} {}",
        key.network,
        key.wallet,
        enum_label(&key.kind),
        describe_subject(&key.subject)
    )
}

fn describe_line(line: &AssetLine) -> String {
    format!(
        "direction={} mint={} reserve={}",
        direction_label(line.direction),
        line.mint.0,
        line.reserve
            .as_ref()
            .map(|id| id.0.as_str())
            .unwrap_or("null")
    )
}

fn all_observation_sources(observation: &Observation) -> Vec<SourceRef> {
    let mut sources = vec![observation.source.clone()];
    sources.extend(observation.corroborating_sources.iter().cloned());
    sources.sort_by_key(|source| (source_origin_label(source.origin), source.locator.clone()));
    sources.dedup_by(|a, b| a.origin == b.origin && a.locator == b.locator);
    sources
}

fn describe_sources(sources: &[SourceRef]) -> String {
    sources
        .iter()
        .map(|source| format!("{}:{}", source_origin_label(source.origin), source.locator))
        .collect::<Vec<_>>()
        .join(",")
}

fn describe_observation(observation: &Observation) -> String {
    let line = observation
        .line
        .as_ref()
        .map(|line| format!(" {}", describe_line(line)))
        .unwrap_or_default();
    let sources = all_observation_sources(observation);
    format!(
        "field={} value={} unit={}{} source={}:{} sources={} observedAt={} dataTime={} slot={}",
        observation.field.as_str(),
        display_value(&observation.value, &observation.unit),
        unit_label(&observation.unit),
        line,
        source_origin_label(observation.source.origin),
        observation.source.locator,
        describe_sources(&sources),
        format_timestamp(observation.observed_at),
        observation
            .data_time
            .map(format_timestamp)
            .unwrap_or_else(|| "unknown".to_string()),
        format_slot(observation.slot)
    )
}

fn render_record_text(out: &mut String, record: &PositionRecord) {
    push_line(
        out,
        &format!(
            "  Position [{}] {}",
            group_label(record.group),
            describe_key(&record.key)
        ),
    );
    if record.observations.is_empty() {
        push_line(out, "    observations: none");
    } else {
        for observation in &record.observations {
            push_line(out, &format!("    - {}", describe_observation(observation)));
        }
    }
    if !record.issues.is_empty() {
        for issue in &record.issues {
            render_issue_text(out, issue, "    ");
        }
    }
}

fn describe_affected(affected: &AffectedItem) -> String {
    match affected {
        AffectedItem::All => "all".to_string(),
        AffectedItem::Section(section) => {
            format!("section:{}", section_label(*section))
        }
        AffectedItem::Account(account) => format!("account:{}", account.as_str()),
        AffectedItem::Field(field) => format!("field:{}", field.as_str()),
        AffectedItem::Position(key) => format!("position:{}", describe_key(key)),
    }
}

fn render_issue_text(out: &mut String, issue: &Issue, indent: &str) {
    let retry = if issue.retryable {
        "retryable"
    } else {
        "not retryable"
    };
    push_line(
        out,
        &format!(
            "{indent}Issue {} ({retry}): {} — next step: {}",
            enum_label(&issue.code),
            issue.reason,
            issue.next_step
        ),
    );
    let affected: Vec<String> = issue.affected.iter().map(describe_affected).collect();
    push_line(out, &format!("{indent}  affects: {}", affected.join(", ")));
}

// ---------------------------------------------------------------------------
// JSON projection
// ---------------------------------------------------------------------------

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_object(fields: &[(&str, String)]) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        out.push_str(value);
    }
    out.push('}');
    out
}

fn json_array(items: Vec<String>) -> String {
    let mut out = String::from("[");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(item);
    }
    out.push(']');
    out
}

fn json_opt<T>(value: Option<&T>, render: impl FnOnce(&T) -> String) -> String {
    match value {
        Some(inner) => render(inner),
        None => "null".to_string(),
    }
}

fn json_bool(value: bool) -> String {
    if value {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

fn json_slot(slot: Option<Slot>) -> String {
    match slot {
        Some(slot) => slot.get().to_string(),
        None => "null".to_string(),
    }
}

fn json_slot_range(range: Option<SlotRange>) -> String {
    match range {
        None => "null".to_string(),
        Some(range) => json_object(&[("min", json_slot(range.min)), ("max", json_slot(range.max))]),
    }
}

/// Render one report as a single JSON document with the declared top-level
/// keys and exact decimal strings.
fn render_report_json(report: &Report) -> String {
    json_object(&[
        ("schemaVersion", json_string(report.schema_version.as_str())),
        ("command", json_string(&command_label(report.command))),
        ("binding", render_binding_json(&report.binding)),
        (
            "scope",
            json_opt(effective_scope(report), render_scope_json),
        ),
        (
            "target",
            json_opt(report.target.as_ref(), render_target_json),
        ),
        (
            "observedAt",
            json_string(&format_timestamp(report.observed_at)),
        ),
        ("slotRange", json_slot_range(report.slot_range)),
        ("scopeVersion", json_string(report.scope_version.as_str())),
        ("coverage", render_coverage_json(&report.coverage)),
        ("status", json_string(status_label(report.status))),
        (
            "groups",
            json_array(report.groups.iter().map(render_group_json).collect()),
        ),
        (
            "positions",
            json_array(report.positions.iter().map(render_record_json).collect()),
        ),
        (
            "issues",
            json_array(report.issues.iter().map(render_issue_json).collect()),
        ),
    ])
}

fn render_binding_json(binding: &Binding) -> String {
    let wallet = binding
        .wallet()
        .map(|wallet| json_string(wallet.as_str()))
        .unwrap_or_else(|| "null".to_string());
    json_object(&[
        ("revision", binding.revision.get().to_string()),
        ("state", json_string(&binding_state_label(binding))),
        ("wallet", wallet),
    ])
}

fn render_scope_json(scope: &Scope) -> String {
    json_object(&[
        ("configId", json_string(&scope.config_id.0)),
        ("network", json_string(scope.network.as_str())),
    ])
}

fn render_target_json(target: &QueryTarget) -> String {
    json_object(&[
        ("requestId", json_string(&target.request_id.0)),
        ("scope", render_scope_json(&target.scope)),
        ("wallet", json_string(target.wallet.as_str())),
        ("bindingRevision", target.binding_revision.get().to_string()),
        (
            "readStartedAt",
            json_string(&format_timestamp(target.read_started_at)),
        ),
        ("pageVersion", json_string(target.page_version.as_str())),
    ])
}

fn render_coverage_json(coverage: &Coverage) -> String {
    json_object(&[
        (
            "sections",
            json_array(coverage.sections.iter().map(render_section_json).collect()),
        ),
        (
            "accounts",
            json_array(coverage.accounts.iter().map(render_account_json).collect()),
        ),
        (
            "conflicts",
            json_array(
                coverage
                    .conflicts
                    .iter()
                    .map(render_conflict_json)
                    .collect(),
            ),
        ),
        ("slotRange", json_slot_range(coverage.slot_range)),
    ])
}

fn render_section_json(section: &SectionEvidence) -> String {
    let indexed = match section.indexed {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    };
    json_object(&[
        ("section", json_string(section_label(section.section))),
        ("indexed", indexed),
        ("appliedSlot", json_slot(section.applied_slot)),
        ("minSlot", json_slot(section.min_slot)),
        ("readAt", json_string(&format_timestamp(section.read_at))),
        (
            "priceUpdatedAt",
            json_opt(section.price_updated_at.as_ref(), |time| {
                json_string(&format_timestamp(*time))
            }),
        ),
        (
            "equityUpdatedAt",
            json_opt(section.equity_updated_at.as_ref(), |time| {
                json_string(&format_timestamp(*time))
            }),
        ),
        ("streamHeld", json_bool(section.stream_held)),
        ("outcome", json_string(&enum_label(&section.outcome))),
        ("issue", json_opt(section.issue.as_ref(), render_issue_json)),
    ])
}

fn render_account_json(account: &AccountEvidence) -> String {
    json_object(&[
        ("obligation", json_string(account.obligation.as_str())),
        ("market", json_string(&account.market.0)),
        ("programOwner", json_string(account.program_owner.as_str())),
        ("walletOwner", json_string(account.wallet_owner.as_str())),
        ("layout", json_string(&account.layout)),
        (
            "programOwnerVerified",
            json_bool(account.program_owner_verified),
        ),
        (
            "walletOwnerVerified",
            json_bool(account.wallet_owner_verified),
        ),
        ("marketVerified", json_bool(account.market_verified)),
        ("layoutSupported", json_bool(account.layout_supported)),
        ("slot", json_slot(account.slot)),
        (
            "observedAt",
            json_string(&format_timestamp(account.observed_at)),
        ),
        ("source", render_source_json(&account.source)),
    ])
}

fn render_source_json(source: &SourceRef) -> String {
    json_object(&[
        ("origin", json_string(&source_origin_label(source.origin))),
        ("locator", json_string(&source.locator)),
    ])
}

fn render_subject_json(subject: &PositionSubject) -> String {
    match subject {
        PositionSubject::Obligation(locator) => json_object(&[
            ("type", json_string("obligation")),
            ("market", json_string(&locator.market.0)),
            ("obligation", json_string(&locator.obligation.0)),
        ]),
        PositionSubject::Vault(locator) => json_object(&[
            ("type", json_string("vault")),
            ("vault", json_string(&locator.vault.0)),
            (
                "productLabel",
                json_opt(locator.product_label.as_ref(), |label| json_string(label)),
            ),
        ]),
        PositionSubject::Strategy(locator) => json_object(&[
            ("type", json_string("strategy")),
            ("strategy", json_string(&locator.strategy.0)),
            ("shareMint", json_string(&locator.share_mint.0)),
        ]),
        PositionSubject::Stake(locator) => json_object(&[
            ("type", json_string("stake")),
            ("farm", json_string(&locator.farm.0)),
            ("mint", json_string(&locator.mint.0)),
            (
                "subAccount",
                json_opt(locator.sub_account.as_ref(), |id| json_string(&id.0)),
            ),
        ]),
        PositionSubject::WithdrawTicket(locator) => json_object(&[
            ("type", json_string("withdraw_ticket")),
            ("ticket", json_string(&locator.ticket.0)),
            (
                "reserve",
                json_opt(locator.reserve.as_ref(), |id| json_string(&id.0)),
            ),
            (
                "vault",
                json_opt(locator.vault.as_ref(), |id| json_string(&id.0)),
            ),
        ]),
        PositionSubject::UnknownProduct(locator) => json_object(&[
            ("type", json_string("unknown_product")),
            ("productName", json_string(&locator.product_name)),
            ("productId", json_string(&locator.product_id.0)),
        ]),
    }
}

fn render_key_json(key: &PositionKey) -> String {
    json_object(&[
        ("network", json_string(key.network.as_str())),
        ("wallet", json_string(key.wallet.as_str())),
        ("kind", json_string(&enum_label(&key.kind))),
        ("subject", render_subject_json(&key.subject)),
    ])
}

fn render_line_json(line: &AssetLine) -> String {
    json_object(&[
        ("direction", json_string(direction_label(line.direction))),
        (
            "reserve",
            json_opt(line.reserve.as_ref(), |id| json_string(&id.0)),
        ),
        ("mint", json_string(&line.mint.0)),
    ])
}

fn render_value_json(value: &ObservationValue) -> String {
    match value {
        ObservationValue::Decimal(decimal) => json_object(&[
            ("kind", json_string("decimal")),
            ("text", json_string(decimal.as_str())),
        ]),
        ObservationValue::Boolean(flag) => json_object(&[
            ("kind", json_string("boolean")),
            ("value", json_bool(*flag)),
        ]),
        ObservationValue::Text(text) => {
            json_object(&[("kind", json_string("text")), ("text", json_string(text))])
        }
        ObservationValue::Null => json_object(&[("kind", json_string("null"))]),
        ObservationValue::Missing(reason) => json_object(&[
            ("kind", json_string("missing")),
            ("reason", json_string(&enum_label(reason))),
        ]),
    }
}

fn render_unit_json(unit: &Unit) -> String {
    match unit {
        Unit::TokenAmount(decimals) => json_object(&[
            ("kind", json_string("token_amount")),
            ("decimals", decimals.to_string()),
        ]),
        Unit::Usd => json_object(&[("kind", json_string("usd"))]),
        Unit::Ratio => json_object(&[("kind", json_string("ratio"))]),
        Unit::Percent => json_object(&[("kind", json_string("percent"))]),
        Unit::Count => json_object(&[("kind", json_string("count"))]),
        Unit::Boolean => json_object(&[("kind", json_string("boolean"))]),
        Unit::Text => json_object(&[("kind", json_string("text"))]),
        Unit::Identifier => json_object(&[("kind", json_string("identifier"))]),
        Unit::Slot => json_object(&[("kind", json_string("slot"))]),
        Unit::Timestamp => json_object(&[("kind", json_string("timestamp"))]),
        Unit::UnixMilliseconds => json_object(&[("kind", json_string("unix_milliseconds"))]),
    }
}

fn render_observation_json(observation: &Observation) -> String {
    let sources = all_observation_sources(observation);
    json_object(&[
        ("key", render_key_json(&observation.key)),
        (
            "line",
            json_opt(observation.line.as_ref(), render_line_json),
        ),
        ("field", json_string(observation.field.as_str())),
        ("value", render_value_json(&observation.value)),
        ("unit", render_unit_json(&observation.unit)),
        ("source", render_source_json(&observation.source)),
        (
            "sources",
            json_array(sources.iter().map(render_source_json).collect()),
        ),
        (
            "observedAt",
            json_string(&format_timestamp(observation.observed_at)),
        ),
        (
            "dataTime",
            json_opt(observation.data_time.as_ref(), |time| {
                json_string(&format_timestamp(*time))
            }),
        ),
        ("slot", json_slot(observation.slot)),
    ])
}

fn render_conflict_json(conflict: &ConflictingObservation) -> String {
    json_object(&[
        ("key", render_key_json(&conflict.key)),
        ("field", json_string(conflict.field.as_str())),
        ("first", render_observation_json(&conflict.first)),
        ("second", render_observation_json(&conflict.second)),
        ("reason", json_string(&conflict.reason)),
    ])
}

fn render_affected_json(affected: &AffectedItem) -> String {
    match affected {
        AffectedItem::All => json_object(&[("kind", json_string("all"))]),
        AffectedItem::Section(section) => json_object(&[
            ("kind", json_string("section")),
            ("section", json_string(section_label(*section))),
        ]),
        AffectedItem::Account(account) => json_object(&[
            ("kind", json_string("account")),
            ("account", json_string(account.as_str())),
        ]),
        AffectedItem::Field(field) => json_object(&[
            ("kind", json_string("field")),
            ("field", json_string(field.as_str())),
        ]),
        AffectedItem::Position(key) => json_object(&[
            ("kind", json_string("position")),
            ("key", render_key_json(key)),
        ]),
    }
}

fn render_issue_json(issue: &Issue) -> String {
    json_object(&[
        ("code", json_string(&enum_label(&issue.code))),
        (
            "affected",
            json_array(issue.affected.iter().map(render_affected_json).collect()),
        ),
        ("reason", json_string(&issue.reason)),
        ("nextStep", json_string(&issue.next_step)),
        ("retryable", json_bool(issue.retryable)),
    ])
}

fn render_record_json(record: &PositionRecord) -> String {
    json_object(&[
        ("key", render_key_json(&record.key)),
        ("group", json_string(&group_label(record.group))),
        (
            "observations",
            json_array(
                record
                    .observations
                    .iter()
                    .map(render_observation_json)
                    .collect(),
            ),
        ),
        (
            "issues",
            json_array(record.issues.iter().map(render_issue_json).collect()),
        ),
    ])
}

fn render_group_json(group: &PositionGroup) -> String {
    json_object(&[
        ("group", json_string(&group_label(group.group))),
        ("label", json_string(&group.label)),
        (
            "positionCount",
            match group.position_count {
                Some(count) => count.to_string(),
                None => "null".to_string(),
            },
        ),
        (
            "records",
            json_array(group.records.iter().map(render_record_json).collect()),
        ),
    ])
}

#[cfg(test)]
mod tests;
