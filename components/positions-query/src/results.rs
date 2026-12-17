//! Crate-internal safe error mapping.

use kamino_agent_data::shapes::{AffectedItem, Issue, IssueCode, SafeError, SafeErrorCode};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_safe_error_code_maps_to_a_stable_issue_row() {
        use SafeErrorCode::*;
        let cases = [
            (InvalidInput, IssueCode::InvalidInput, false),
            (SensitiveInput, IssueCode::InvalidInput, false),
            (NotConfirmed, IssueCode::InvalidInput, false),
            (SettingUnreadable, IssueCode::SettingUnreadable, false),
            (
                SettingInvalidVersion,
                IssueCode::SettingInvalidVersion,
                false,
            ),
            (SettingCorrupt, IssueCode::SettingCorrupt, false),
            (Unbound, IssueCode::Unbound, false),
            (WriteConflict, IssueCode::WriteConflict, true),
            (WriteNotSubmitted, IssueCode::WriteNotSubmitted, true),
            (WriteUncertain, IssueCode::WriteUncertain, false),
            (UnsupportedSource, IssueCode::UnsupportedNetwork, false),
            (SourceFailed, IssueCode::SourceFailed, true),
            (TimedOut, IssueCode::Timeout, true),
            (PendingVerification, IssueCode::PendingVerification, false),
            (ContractViolation, IssueCode::ContractViolation, false),
            (OutputFailed, IssueCode::ContractViolation, false),
        ];
        for (code, issue_code, retryable) in cases {
            let issue = issue_from_safe_error(&SafeError::new(code, "safe message"));
            assert_eq!(issue.code, issue_code);
            assert_eq!(issue.retryable, retryable);
            assert_eq!(issue.reason, "safe message");
            assert!(!issue.next_step.is_empty());
            assert_eq!(issue.affected, vec![AffectedItem::All]);
        }
    }
}
