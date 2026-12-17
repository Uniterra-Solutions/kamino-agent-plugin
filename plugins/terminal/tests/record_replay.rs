//! Record-and-replay tests for the terminal plugin.

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_terminal::{
    OutputProjectionTask, TerminalIo, parse_address_input, read_address_candidate,
};

const NOW: i64 = 1_700_000_000_000;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

// ---------------------------------------------------------------------------
// Terminal replay: one recorded report projects deterministically
// ---------------------------------------------------------------------------

#[test]
fn terminal_replays_recorded_report_projection_and_redacts_rejected_input() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"missing_and_true_zero\""));
    assert!(vectors.contains("\"negative_pnl_ratio\""));

    let report = Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::ViewBinding,
        binding: Binding::unbound(Revision::INITIAL),
        scope: Some(scope()),
        target: None,
        observed_at: Timestamp::from_millis(NOW),
        slot_range: None,
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Complete,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: Vec::new(),
    };
    let first_text = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
    });
    let first_json = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Json,
    });
    let replay_text = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
    });
    let replay_json = OutputProjectionTask::run(OutputRequest {
        report,
        mode: OutputMode::Json,
    });
    assert_eq!(first_text.terminal.name(), "TextRendered");
    assert_eq!(first_json.terminal.name(), "JsonRendered");
    assert_eq!(first_text.result, replay_text.result);
    assert_eq!(first_json.result, replay_json.result);
    let rendered_text = match first_text.result {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected rendered text, got {other:?}"),
    };
    let rendered_json = match first_json.result {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected rendered json, got {other:?}"),
    };
    assert!(rendered_text.contains("Status: complete"));
    assert!(rendered_json.starts_with('{') && rendered_json.ends_with('}'));
    assert!(rendered_json.contains("\"schemaVersion\""));

    // A recorded rejected input line is never echoed anywhere in the result.
    let raw = "[11,22,33,44,55,66,77,88]";
    let rejected = parse_address_input(raw);
    match rejected {
        ProcessResult::Refused(error) => {
            assert!(!error.message.contains("11,22"));
            assert!(!format!("{error:?}").contains("11,22"));
        }
        other => panic!("expected refusal, got {other:?}"),
    }
    let mut io = RejectingTerminal;
    let outcome = read_address_candidate(&mut io);
    assert_eq!(outcome.terminal.name(), "AddressAccepted");
    assert_eq!(
        format!("{:?}", outcome.result),
        "Completed(AddressCandidate(<redacted>))"
    );
}

struct RejectingTerminal;

impl TerminalIo for RejectingTerminal {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        Ok(Some("[11,22,33,44,55,66,77,88]\n".to_string()))
    }

    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        Ok(())
    }
}
