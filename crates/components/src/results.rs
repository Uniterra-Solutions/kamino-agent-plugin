//! Pure classification and accessors over process result shapes.

use kamino_agent_data::contracts::{ProcessResult, ProcessResultClass};
use kamino_agent_data::shapes::SafeError;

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
