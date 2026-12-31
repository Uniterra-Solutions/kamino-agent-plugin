//! Crate-internal safe error and process result helpers.

use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::positions::JSON_SCHEMA_VERSION;
use uniclaviger_data::shapes::{
    AffectedItem, Binding, CommandKind, Completeness, Coverage, FormatVersion, Issue, IssueCode,
    PageVersion, Report, SafeError, SafeErrorCode, Scope, Timestamp,
};

/// Construct the owner's frozen binding report facts from one declared
/// command, binding answer, scope and observation context.
#[allow(clippy::too_many_arguments)]
pub(crate) fn binding_report(
    command: CommandKind,
    binding: Binding,
    scope: Scope,
    observed_at: Timestamp,
    page_version: PageVersion,
    status: Completeness,
    issues: Vec<Issue>,
) -> Report {
    Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command,
        binding,
        scope: Some(scope),
        target: None,
        observed_at,
        slot_range: None,
        scope_version: page_version,
        status,
        proven_empty_scope: false,
        requires_retry: issues.iter().any(|issue| issue.retryable),
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues,
    }
}

/// Map a safe error to the stable user-facing issue row.
pub(crate) fn issue_from_safe_error(error: &SafeError) -> Issue {
    let (code, retryable, next_step) = match error.code {
        SafeErrorCode::InvalidInput
        | SafeErrorCode::SensitiveInput
        | SafeErrorCode::NotConfirmed => (
            IssueCode::InvalidInput,
            false,
            "provide a valid Solana Base58 public address (32 bytes); never enter a secret key",
        ),
        SafeErrorCode::SettingUnreadable => (
            IssueCode::SettingUnreadable,
            false,
            "verify the local binding setting file and permissions",
        ),
        SafeErrorCode::SettingInvalidVersion => (
            IssueCode::SettingInvalidVersion,
            false,
            "keep the file intact and use a supported configuration version",
        ),
        SafeErrorCode::SettingCorrupt => (
            IssueCode::SettingCorrupt,
            false,
            "keep the file intact and verify the binding setting content",
        ),
        SafeErrorCode::Unbound => (IssueCode::Unbound, false, "bind a public address first"),
        SafeErrorCode::WriteConflict => (
            IssueCode::WriteConflict,
            true,
            "view the current binding and confirm the change again",
        ),
        SafeErrorCode::WriteNotSubmitted => (
            IssueCode::WriteNotSubmitted,
            true,
            "check the local binding setting before retrying",
        ),
        SafeErrorCode::WriteUncertain => (
            IssueCode::WriteUncertain,
            false,
            "check the local binding setting before retrying; do not assume old or new value",
        ),
        SafeErrorCode::UnsupportedSource => (
            IssueCode::UnsupportedNetwork,
            false,
            "verify the network/source mapping",
        ),
        SafeErrorCode::SourceFailed => (IssueCode::SourceFailed, true, "retry the query"),
        SafeErrorCode::TimedOut => (IssueCode::Timeout, true, "retry the query"),
        SafeErrorCode::PendingVerification => (
            IssueCode::PendingVerification,
            false,
            "verify the field definition against a dated frontend sample",
        ),
        SafeErrorCode::ContractViolation | SafeErrorCode::OutputFailed => (
            IssueCode::ContractViolation,
            false,
            "discard the mismatched task result and retry",
        ),
    };
    Issue {
        code,
        affected: vec![AffectedItem::All],
        reason: error.message.clone(),
        next_step: next_step.to_string(),
        retryable,
    }
}

/// The safe error carried by a non-completed result, if any.
pub(crate) fn process_result_error<T>(result: &ProcessResult<T>) -> Option<&SafeError> {
    match result {
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => Some(error),
        ProcessResult::Completed(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_completed_result_carries_its_safe_error() {
        let completed: ProcessResult<u64> = ProcessResult::Completed(7);
        assert!(process_result_error(&completed).is_none());
        for result in [
            ProcessResult::<u64>::Refused(SafeError::new(SafeErrorCode::InvalidInput, "bad")),
            ProcessResult::<u64>::Unavailable(SafeError::new(
                SafeErrorCode::SourceFailed,
                "unavailable",
            )),
            ProcessResult::<u64>::Failed(SafeError::new(SafeErrorCode::TimedOut, "failed")),
        ] {
            assert!(process_result_error(&result).is_some());
        }
    }
}
