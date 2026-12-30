//! Pure data shapes and neutral version constants for the files under
//! `contracts/positions/`.
//!
//! The JSON files are decoded only by the store static resource adapter; this
//! module holds only cross-boundary value shapes with no loader, cache or
//! lookup behavior.
//!
//! ```compile_fail
//! use uniclaviger_data::positions::FieldCatalog;
//! let _ = FieldCatalog::select_for_query;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::positions::load_field_catalog;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::positions::field_catalog;
//! ```

use std::collections::BTreeMap;

use serde::Deserialize;
use uniclaviger_kernel::data;

/// Field catalog contract version.
pub const CONTRACT_VERSION: &str = "wallet-positions/v1";
/// Frozen Positions page field version.
pub const PAGE_VERSION: &str = "portfolio-positions@2026-12-18.1";
/// Local binding configuration format version.
pub const CONFIG_VERSION: &str = "binding-config/v1";
/// CLI JSON output schema version.
pub const JSON_SCHEMA_VERSION: &str = "cli-output/v1";
/// Date of the public source comparison.
pub const REFERENCE_DATE: &str = "2026-12-18";

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct ContractVersions {
        pub contract_version: String,
        pub page_version: String,
        pub config_version: String,
        pub json_schema_version: String,
        pub reference_date: String,
        pub compatibility: CompatibilityRules,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct CompatibilityRules {
        pub json_breaking_change: String,
        pub config_unknown_version: String,
        pub field_catalog_change: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct FieldCatalog {
        pub page_version: String,
        pub contract_version: String,
        pub reference_date: String,
        pub fields: Vec<FieldContract>,
        pub pending_verification: Vec<PendingVerification>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct FieldContract {
        pub id: String,
        pub page_version: String,
        pub group: String,
        pub display_name: String,
        pub applies_when: String,
        pub definition: String,
        pub unit: String,
        pub source: FieldSource,
        pub source_time: String,
        pub display_precision: String,
        pub missing_semantics: String,
        pub fixed_samples: Vec<String>,
        pub verification: FieldVerification,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct FieldSource {
        pub kind: String,
        pub endpoint: String,
        pub locator: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct FieldVerification {
        pub status: String,
        pub source: String,
        pub note: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct PendingVerification {
        pub field_id: String,
        pub area: String,
        pub reason: String,
        pub impact: String,
        pub affected_fields: Vec<String>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct ValueSemantics {
        pub page_version: String,
        pub reference_date: String,
        pub contract_version: String,
        pub value_kinds: Vec<ValueKindDefinition>,
        pub unit_definitions: Vec<UnitDefinition>,
        pub missing_rules: Vec<MissingRuleDefinition>,
        pub rate_display: RateDisplayRule,
        pub precision_rules: Vec<String>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct ValueKindDefinition {
        pub kind: String,
        pub rule: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct UnitDefinition {
        pub unit: String,
        pub definition: String,
        pub display: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct MissingRuleDefinition {
        pub code: String,
        pub field_meaning: String,
        pub storage: String,
        pub not_zero: bool,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct RateDisplayRule {
        pub rule: String,
        pub example_input: String,
        pub example_output: String,
        pub never_derive_earned_amount_from_apy: bool,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct MintDecimalsCatalog {
        pub page_version: String,
        pub contract_version: String,
        pub reference_date: String,
        pub source: String,
        pub notes: String,
        pub mints: Vec<MintDecimalsEntry>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct MintDecimalsEntry {
        pub symbol: String,
        pub mint: String,
        pub decimals: u8,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct SourceMap {
        pub page_version: String,
        pub reference_date: String,
        pub sections: Vec<SectionMapping>,
        pub supplemental: Vec<SupplementalSource>,
        pub read_budget: ReadBudget,
        pub pending_sources: Vec<PendingSource>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct SectionMapping {
        pub portfolio_section: String,
        pub page_group: String,
        pub primary_source: String,
        pub display_rule: String,
        pub dedup_rule: String,
        pub verification_status: String,
        pub notes: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct SupplementalSource {
        pub field_domain: String,
        pub endpoint: String,
        pub granularity: String,
        pub returns: Vec<String>,
        pub quality_rules: Vec<String>,
        pub verification_status: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct ReadBudget {
        pub formula: String,
        pub symbols: BTreeMap<String, String>,
        pub dedup_rule: String,
        pub note: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct PendingSource {
        pub area: String,
        pub reason: String,
        pub impact: String,
    }
}
