//! Policy mapping from a contract field record to a field requirement.

use uniclaviger_data::contracts::{
    FieldApplicabilityStatus, FieldRequirement, FieldRequirementStatus,
};
use uniclaviger_data::positions::{FieldCatalog, FieldContract};
use uniclaviger_data::shapes::{FieldId, SourceOrigin};

/// Answer page-catalog field applicability for one attributed observation
/// field: mapped, pending verification with the catalog's declared reason, or
/// unmapped. This is the single field applicability judgement shared by the
/// full reconciliation pipeline and the query projection; query gap issues are
/// projected separately by the report owner.
pub(super) fn field_applicability_status(
    catalog: &FieldCatalog,
    field: &FieldId,
) -> FieldApplicabilityStatus {
    match super::catalog_field(catalog, field) {
        None => FieldApplicabilityStatus::Unmapped,
        Some(contract) => {
            if contract.verification.status == "pending"
                || super::catalog_pending(catalog, &contract.id).is_some()
            {
                let reason = super::catalog_pending(catalog, &contract.id)
                    .map(|pending| pending.reason.clone())
                    .unwrap_or_else(|| contract.verification.note.clone());
                FieldApplicabilityStatus::Pending { reason }
            } else {
                FieldApplicabilityStatus::Mapped
            }
        }
    }
}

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
    use uniclaviger_data::positions::FieldCatalog;

    fn field_catalog() -> FieldCatalog {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../contracts/positions/field-catalog.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("read field catalog fixture"))
            .expect("parse field catalog fixture")
    }

    fn catalog_field<'a>(catalog: &'a FieldCatalog, id: &str) -> &'a FieldContract {
        catalog
            .fields
            .iter()
            .find(|row| row.id == id)
            .expect("field row")
    }

    #[test]
    fn contract_rows_map_source_and_verification_status() {
        let catalog = field_catalog();
        let field = catalog_field(&catalog, "multiply.pnl");
        let requirement = field_requirement_from_contract(field);
        assert_eq!(requirement.field.as_str(), "multiply.pnl");
        assert_eq!(requirement.verification, FieldRequirementStatus::Verified);
        assert_eq!(requirement.source, SourceOrigin::MetricsApi);
        assert!(requirement.requires_metrics);

        let pending = catalog_field(&catalog, "earn.total_earned");
        let requirement = field_requirement_from_contract(pending);
        assert_eq!(
            requirement.verification,
            FieldRequirementStatus::PendingVerification
        );
        assert_eq!(requirement.source, SourceOrigin::MetricsApi);

        let network = catalog_field(&catalog, "common.network");
        let requirement = field_requirement_from_contract(network);
        assert_eq!(requirement.source, SourceOrigin::LocalSettings);
        assert_eq!(requirement.verification, FieldRequirementStatus::Verified);
        assert!(!requirement.requires_metrics);
    }

    #[test]
    fn field_applicability_status_maps_mapped_pending_and_unmapped_fields() {
        let catalog = field_catalog();
        assert_eq!(
            field_applicability_status(&catalog, &FieldId::new("borrowing.deposit_quantity")),
            FieldApplicabilityStatus::Mapped
        );
        let pending = field_applicability_status(&catalog, &FieldId::new("earn.total_earned"));
        match pending {
            FieldApplicabilityStatus::Pending { reason } => assert!(!reason.trim().is_empty()),
            other => panic!("pending catalog field must answer Pending, got {other:?}"),
        }
        assert_eq!(
            field_applicability_status(&catalog, &FieldId::new("missing.field")),
            FieldApplicabilityStatus::Unmapped
        );
        for field in &catalog.fields {
            let id = FieldId::new(field.id.clone());
            let status = field_applicability_status(&catalog, &id);
            if field.verification.status == "pending" {
                assert!(matches!(status, FieldApplicabilityStatus::Pending { .. }));
            } else {
                assert_eq!(status, FieldApplicabilityStatus::Mapped);
            }
        }
    }

    #[test]
    fn every_catalog_row_maps_to_a_typed_requirement() {
        let catalog = field_catalog();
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
