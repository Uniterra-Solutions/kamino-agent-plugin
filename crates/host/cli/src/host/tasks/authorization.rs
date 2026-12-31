//! Versioned execution authorization wiring for the v2 position flow.
//!
//! The formal configuration starts closed: no public constructor, URL,
//! environment variable, compile-time test switch or arbitrary `HostConfig`
//! value can turn execution on. Only the source-reviewed D1 B approval record
//! below may produce `ExplicitlyAuthorized`, and only when a caller explicitly
//! builds the reviewed formal wiring value. The isolated test assembly mounts
//! this same module by path; the production runner keeps its default closed.

#![allow(dead_code)]

use uniclaviger_component_write_transaction::PositionExecutionAuthority;
use uniclaviger_data::position::{POSITION_POLICY_VERSION, PositionError};

/// Policy version bound to the reviewed execution wiring. It must track the
/// frozen v2 position policy version.
pub(super) const POSITION_EXECUTION_POLICY_VERSION: u16 = 2;

/// Explicit chairman decision recorded in the plan amendments:
/// D1 B (2026-12-25) — mainnet explicit `--execute --confirm-digest` write is
/// allowed while the default remains simulate-only. This constant is the only
/// approval marker; it is reviewed in source control, never supplied at run
/// time.
const D1_B_APPROVAL_RECORD: &str =
    "2026-12-25T11:55:24Z D1 B approved: explicit --execute --confirm-digest only";

const REVIEWED_APPROVAL_IS_PRESENT: bool = true;

/// Formal execution wiring posture. `Closed` is the default for every public
/// runner constructor and cannot be changed by URL, environment, test cfg or
/// `HostConfig` fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum FormalExecutionWiring {
    #[default]
    Closed,
    ReviewedD1B,
}

impl FormalExecutionWiring {
    /// Reviewed production D1 B wiring constructor. This is the single
    /// explicit production source path that selects `ReviewedD1B`; it is used
    /// by the reviewed production `RealTaskRunner::production_d1_b`
    /// constructor and never reads URLs, environment values, `HostConfig`
    /// fields or test cfg switches.
    pub(super) const fn production_d1_b() -> Self {
        Self::ReviewedD1B
    }

    pub(super) const fn is_closed(self) -> bool {
        matches!(self, Self::Closed)
    }

    pub(super) fn authority(self) -> PositionExecutionAuthority {
        match self {
            Self::Closed => PositionExecutionAuthority::Disabled,
            Self::ReviewedD1B => {
                if REVIEWED_APPROVAL_IS_PRESENT
                    && !D1_B_APPROVAL_RECORD.is_empty()
                    && POSITION_EXECUTION_POLICY_VERSION == POSITION_POLICY_VERSION
                {
                    PositionExecutionAuthority::ExplicitlyAuthorized
                } else {
                    PositionExecutionAuthority::Disabled
                }
            }
        }
    }

    /// Single effect gate shared by every execution port: a closed formal
    /// wiring refuses before touching store, signer or RPC.
    pub(super) fn require_authorized(self) -> Result<(), PositionError> {
        match self.authority() {
            PositionExecutionAuthority::ExplicitlyAuthorized => Ok(()),
            PositionExecutionAuthority::Disabled => Err(PositionError::ExecutionDisabled),
        }
    }
}

/// Default formal configuration: execution is closed.
pub(super) fn default_formal_execution_wiring() -> FormalExecutionWiring {
    FormalExecutionWiring::default()
}
