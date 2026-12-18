//! Policy mapping from a contract field record to a field requirement.

use kamino_agent_data::contracts::{FieldRequirement, FieldRequirementStatus};
use kamino_agent_data::positions::FieldContract;
use kamino_agent_data::shapes::{FieldId, SourceOrigin};

/// Extract the typed field requirement for one page-contract field.
#[allow(dead_code)]
pub(super) fn field_requirement_from_contract(contract: &FieldContract) -> FieldRequirement {
    let source = match contract.source.kind.as_str() {
        "portfolio_api" => SourceOrigin::PortfolioApi,
        "klend_program" => SourceOrigin::KlendProgram,
        "metrics_api" => SourceOrigin::MetricsApi,
        "local_settings" => SourceOrigin::LocalSettings,
        "host_clock" => SourceOrigin::HostClock,
        "evidence_reduction" => SourceOrigin::EvidenceReduction,
        _ => SourceOrigin::Contract,
    };
    let requires_metrics = matches!(
        contract.source.kind.as_str(),
        "metrics_api" | "portfolio_api"
    ) && (contract.id.contains("pnl")
        || contract.id.contains("apy")
        || contract.id.contains("apr")
        || contract.id.contains("yield")
        || contract.id.contains("usd"));
    FieldRequirement {
        field: FieldId::new(contract.id.clone()),
        group: contract.group.clone(),
        applies_when: contract.applies_when.clone(),
        unit: contract.unit.clone(),
        source,
        source_time: contract.source_time.clone(),
        requires_metrics,
        verification: if contract.verification.status == "pending" {
            FieldRequirementStatus::PendingVerification
        } else {
            FieldRequirementStatus::Verified
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kamino_agent_data::positions::load_field_catalog;

    #[test]
    fn contract_rows_map_source_and_verification_status() {
        let catalog = load_field_catalog().unwrap();
        let field = catalog.get("multiply.pnl").unwrap();
        let requirement = field_requirement_from_contract(field);
        assert_eq!(requirement.field.as_str(), "multiply.pnl");
        assert_eq!(requirement.verification, FieldRequirementStatus::Verified);
        assert_eq!(requirement.source, SourceOrigin::MetricsApi);
        assert!(requirement.requires_metrics);

        let pending = catalog.get("earn.total_earned").unwrap();
        let requirement = field_requirement_from_contract(pending);
        assert_eq!(
            requirement.verification,
            FieldRequirementStatus::PendingVerification
        );
        assert_eq!(requirement.source, SourceOrigin::MetricsApi);

        let network = catalog.get("common.network").unwrap();
        let requirement = field_requirement_from_contract(network);
        assert_eq!(requirement.source, SourceOrigin::LocalSettings);
        assert_eq!(requirement.verification, FieldRequirementStatus::Verified);
        assert!(!requirement.requires_metrics);
    }

    #[test]
    fn every_catalog_row_maps_to_a_typed_requirement() {
        let catalog = load_field_catalog().unwrap();
        let mut ok_pending = 0usize;
        let mut ok_verified = 0usize;
        for field in &catalog.fields {
            let requirement = field_requirement_from_contract(field);
            assert!(!requirement.applies_when.trim().is_empty());
            assert!(!requirement.unit.trim().is_empty());
            assert!(!requirement.source_time.trim().is_empty());
            match requirement.verification {
                FieldRequirementStatus::Verified => ok_verified += 1,
                FieldRequirementStatus::PendingVerification => ok_pending += 1,
            }
        }
        assert!(ok_verified > 0);
        assert!(ok_pending > 0);
    }
}
