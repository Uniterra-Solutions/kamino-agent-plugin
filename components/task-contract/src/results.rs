//! Pure classification and accessors over process result shapes.

use kamino_agent_data::contracts::{ProcessResult, ProcessResultClass};
use kamino_agent_data::shapes::{AffectedItem, Issue, IssueCode, SafeError, SafeErrorCode};

/// Map a safe error to the stable user-facing issue row. This classification
/// belongs to the component layer; the Host only receives the resulting task
/// answer and never branches on error codes itself.
pub fn issue_from_safe_error(error: &SafeError) -> Issue {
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

/// Classify a terminal task result.
pub fn process_result_class<T>(result: &ProcessResult<T>) -> ProcessResultClass {
    match result {
        ProcessResult::Completed(_) => ProcessResultClass::Completed,
        ProcessResult::Refused(_) => ProcessResultClass::Refused,
        ProcessResult::Unavailable(_) => ProcessResultClass::Unavailable,
        ProcessResult::Failed(_) => ProcessResultClass::Failed,
    }
}

/// Whether a terminal task result completed.
pub fn process_result_is_completed<T>(result: &ProcessResult<T>) -> bool {
    matches!(result, ProcessResult::Completed(_))
}

/// The safe error carried by a non-completed result, if any.
pub fn process_result_error<T>(result: &ProcessResult<T>) -> Option<&SafeError> {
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
    use kamino_agent_data::shapes::SafeErrorCode;

    #[test]
    fn result_class_and_error_are_derived_from_the_shape() {
        let completed: ProcessResult<u64> = ProcessResult::Completed(7);
        assert_eq!(
            process_result_class(&completed),
            ProcessResultClass::Completed
        );
        assert!(process_result_is_completed(&completed));
        assert!(process_result_error(&completed).is_none());
        for (result, expected) in [
            (
                ProcessResult::<u64>::Refused(SafeError::new(SafeErrorCode::InvalidInput, "bad")),
                ProcessResultClass::Refused,
            ),
            (
                ProcessResult::<u64>::Unavailable(SafeError::new(
                    SafeErrorCode::SourceFailed,
                    "unavailable",
                )),
                ProcessResultClass::Unavailable,
            ),
            (
                ProcessResult::<u64>::Failed(SafeError::new(SafeErrorCode::TimedOut, "failed")),
                ProcessResultClass::Failed,
            ),
        ] {
            assert_eq!(process_result_class(&result), expected);
            assert!(!process_result_is_completed(&result));
            assert!(process_result_error(&result).is_some());
        }
    }
}
