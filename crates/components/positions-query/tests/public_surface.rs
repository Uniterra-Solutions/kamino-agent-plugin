//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Remove comments and string literals so scanning only sees Rust declarations.
fn strip_comments_and_strings(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut index = 0;
    let mut block_depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if block_depth > 0 {
            if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                block_depth += 1;
                out.push_str("  ");
                index += 2;
            } else if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_depth -= 1;
                out.push_str("  ");
                index += 2;
            } else {
                out.push(if byte == b'\n' { '\n' } else { ' ' });
                index += 1;
            }
            continue;
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            out.push(if byte == b'\n' { '\n' } else { ' ' });
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            while index < bytes.len() && bytes[index] != b'\n' {
                out.push(' ');
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_depth = 1;
            out.push_str("  ");
            index += 2;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            out.push(' ');
            index += 1;
            continue;
        }
        out.push(byte as char);
        index += 1;
    }
    out
}

fn tokenize(cleaned: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for character in cleaned.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            current.push(character);
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            if !character.is_whitespace() {
                tokens.push(character.to_string());
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// List every bare `pub` declaration (excluding `pub(crate)`/`pub(super)`).
fn public_declarations(source: &str) -> Vec<String> {
    let tokens = tokenize(&strip_comments_and_strings(source));
    let mut declarations = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if tokens[index] != "pub" || tokens.get(index + 1).map(String::as_str) == Some("(") {
            index += 1;
            continue;
        }
        let Some(next) = tokens.get(index + 1) else {
            break;
        };
        match next.as_str() {
            "mod" | "struct" | "enum" | "trait" | "type" | "const" | "static" | "fn" => {
                let name = tokens.get(index + 2).cloned().unwrap_or_default();
                let kind = if next == "mod" {
                    "module"
                } else {
                    next.as_str()
                };
                declarations.push(format!("{kind} {name}"));
                index += 3;
            }
            "use" => {
                let start = index;
                let mut end = index + 2;
                while end < tokens.len() && tokens[end] != ";" {
                    end += 1;
                }
                let statement = tokens[start..=end.min(tokens.len() - 1)].join("");
                declarations.push(statement);
                index = end + 1;
            }
            _ => {
                // Either a public field (`pub name: Type`) or the machine!
                // declaration (`pub query_flow {`).
                let name = next.clone();
                match tokens.get(index + 2).map(String::as_str) {
                    Some(":") => declarations.push(format!("field {name}")),
                    Some("{") => declarations.push(format!("module {name}")),
                    _ => declarations.push(format!("unknown {name}")),
                }
                index += 1;
            }
        }
    }
    declarations
}

fn declaration(path: &str, text: &str) -> String {
    format!("{path}: {text}")
}

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod query_task;"]);

    let mut files = Vec::new();
    collect_sources(&root.join("src"), &mut files);
    files.sort();
    let mut actual = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).expect("read source");
        let relative = path
            .strip_prefix(root.join("src"))
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        for declaration in public_declarations(&text) {
            actual.push(format!("{relative}: {declaration}"));
        }
    }
    actual.sort();

    let mut expected = vec![
        declaration("lib.rs", "module query_task"),
        declaration(
            "lib.rs",
            "pubusequery_task::{AccountEvidenceRequirement,FieldSupplementGroup,FieldSupplementRequirement,FreezeTargetInput,FreezeTargetOutcome,FreezeTargetSession,FreezeTargetStart,QueryDispatch,QueryPlan,QueryReply,QueryStart,QueryTask,QueryTaskInput,QueryTaskOutcome,QueryTaskReport,QueryTaskSession,ReplyKind,RequiredField,SealReportInput,SealReportOutcome,SealReportSession,SealReportStart,SectionKind,SectionRequirement,freeze_target_flow,query_flow,seal_report_flow,};",
        ),
        declaration("query/mod.rs", "module freeze_target_flow"),
        declaration("query/mod.rs", "module query_flow"),
        declaration(
            "query/mod.rs",
            "pubuseseal::{SealReportInput,SealReportOutcome,SealReportSession,SealReportStart,seal_report_flow,};",
        ),
        declaration(
            "query/mod.rs",
            "pubusesession::{AccountEvidenceRequirement,FieldSupplementGroup,FieldSupplementRequirement,FreezeTargetInput,FreezeTargetOutcome,FreezeTargetSession,FreezeTargetStart,QueryDispatch,QueryPlan,QueryReply,QueryStart,ReplyKind,RequiredField,SectionKind,SectionRequirement,};",
        ),
        declaration("query/seal.rs", "module seal_report_flow"),
        declaration("query/seal.rs", "enum SealReportInput"),
        declaration("query/seal.rs", "enum SealReportOutcome"),
        declaration("query/seal.rs", "field request"),
        declaration("query/seal.rs", "fn advance"),
        declaration("query/seal.rs", "fn new"),
        declaration("query/seal.rs", "struct SealReportSession"),
        declaration("query/seal.rs", "struct SealReportStart"),
        declaration("query/session.rs", "const ALL"),
        declaration("query/session.rs", "enum FreezeTargetInput"),
        declaration("query/session.rs", "enum FreezeTargetOutcome"),
        declaration("query/session.rs", "enum QueryDispatch"),
        declaration("query/session.rs", "enum ReplyKind"),
        declaration("query/session.rs", "enum SectionKind"),
        declaration("query/session.rs", "field evidence"),
        declaration("query/session.rs", "field field"),
        declaration("query/session.rs", "field program_id"),
        declaration("query/session.rs", "field kind"),
        declaration("query/session.rs", "field account_program_id"),
        declaration("query/session.rs", "field required_fields"),
        declaration("query/session.rs", "field page_version"),
        declaration("query/session.rs", "field page_version"),
        declaration("query/session.rs", "field pricing"),
        declaration("query/session.rs", "field pricing"),
        declaration("query/session.rs", "field read_started_at"),
        declaration("query/session.rs", "field read_started_at"),
        declaration("query/session.rs", "field request_id"),
        declaration("query/session.rs", "field request_id"),
        declaration("query/session.rs", "field scope"),
        declaration("query/session.rs", "field scope"),
        declaration("query/session.rs", "field binding_result"),
        declaration("query/session.rs", "field sections"),
        declaration("query/session.rs", "field sections"),
        declaration("query/session.rs", "field groups"),
        declaration("query/session.rs", "field key"),
        declaration("query/session.rs", "field fields"),
        declaration("query/session.rs", "field subject_key"),
        declaration("query/session.rs", "field target"),
        declaration("query/session.rs", "field target"),
        declaration("query/session.rs", "field target"),
        declaration("query/session.rs", "field target_result"),
        declaration("query/session.rs", "fn accounts"),
        declaration("query/session.rs", "fn advance"),
        declaration("query/session.rs", "fn all_sections"),
        declaration("query/session.rs", "fn fields"),
        declaration("query/session.rs", "fn new"),
        declaration("query/session.rs", "fn other"),
        declaration("query/session.rs", "fn requirements_for"),
        declaration("query/session.rs", "fn sections"),
        declaration("query/session.rs", "fn target"),
        declaration("query/session.rs", "fn with_subject_key"),
        declaration("query/session.rs", "struct AccountEvidenceRequirement"),
        declaration("query/session.rs", "struct FreezeTargetSession"),
        declaration("query/session.rs", "struct FreezeTargetStart"),
        declaration("query/session.rs", "struct FieldSupplementGroup"),
        declaration("query/session.rs", "struct FieldSupplementRequirement"),
        declaration("query/session.rs", "struct QueryPlan"),
        declaration("query/session.rs", "struct QueryReply"),
        declaration("query/session.rs", "struct QueryStart"),
        declaration("query/session.rs", "struct RequiredField"),
        declaration("query/session.rs", "struct SectionRequirement"),
        declaration("query_task.rs", "enum QueryTaskInput"),
        declaration("query_task.rs", "enum QueryTaskOutcome"),
        declaration("query_task.rs", "field contract_errors"),
        declaration("query_task.rs", "field report"),
        declaration("query_task.rs", "fn advance"),
        declaration("query_task.rs", "fn new"),
        declaration(
            "query_task.rs",
            "pubusecrate::query::{AccountEvidenceRequirement,FieldSupplementGroup,FieldSupplementRequirement,FreezeTargetInput,FreezeTargetOutcome,FreezeTargetSession,FreezeTargetStart,QueryDispatch,QueryPlan,QueryReply,QueryStart,ReplyKind,RequiredField,SealReportInput,SealReportOutcome,SealReportSession,SealReportStart,SectionKind,SectionRequirement,freeze_target_flow,query_flow,seal_report_flow,};",
        ),
        declaration("query_task.rs", "struct QueryTask"),
        declaration("query_task.rs", "struct QueryTaskReport"),
        declaration("query_task.rs", "struct QueryTaskSession"),
    ];
    expected.sort();
    assert_eq!(
        actual, expected,
        "public declarations must match the frozen query task allowlist"
    );

    for declaration in &actual {
        let lower = declaration.to_lowercase();
        assert!(
            !declaration.contains("Portfolio")
                && !declaration.contains("Metrics")
                && !declaration.contains("Metric")
                && !declaration.contains("TaskKind")
                && !lower.contains("klend"),
            "concrete source or task-kind noun leaked into the component contract: {declaration}"
        );
    }

    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = [
        "uniclaviger-component-task-contract",
        "uniclaviger-data",
        "uniclaviger-kernel",
    ];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("uniclaviger-") {
            continue;
        }
        assert!(
            allowed
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
}
