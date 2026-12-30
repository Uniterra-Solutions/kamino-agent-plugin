//! Loaders and typed views for the files under `contracts/positions/`.
//!
//! The JSON files are the single source of truth for the page field catalog,
//! source mapping, config/JSON versions, missing-value semantics and unit
//! definitions. They are embedded at compile time so offline tests and later
//! tasks read exactly the declared contract.
//!
//! ```compile_fail
//! use uniclaviger_data::positions::FieldCatalog;
//! let _ = FieldCatalog::select_for_query;
//! ```

use std::collections::BTreeMap;
use std::sync::OnceLock;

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

const VERSIONS_JSON: &str = include_str!("../../../../contracts/positions/versions.json");
const FIELD_CATALOG_JSON: &str = include_str!("../../../../contracts/positions/field-catalog.json");
const SOURCE_MAP_JSON: &str = include_str!("../../../../contracts/positions/source-map.json");
const VALUE_SEMANTICS_JSON: &str =
    include_str!("../../../../contracts/positions/value-semantics.json");
const MINT_DECIMALS_JSON: &str = include_str!("../../../../contracts/positions/mint-decimals.json");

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

impl FieldCatalog {
    pub fn get(&self, id: &str) -> Option<&FieldContract> {
        self.fields.iter().find(|field| field.id == id)
    }

    pub fn pending_for(&self, id: &str) -> Option<&PendingVerification> {
        self.pending_verification
            .iter()
            .find(|pending| pending.field_id == id)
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

impl MintDecimalsCatalog {
    /// Look up the mint-specific token decimals; unknown mints return `None`.
    pub fn decimals_for(&self, mint: &str) -> Option<u8> {
        self.mints
            .iter()
            .find(|entry| entry.mint == mint)
            .map(|entry| entry.decimals)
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

/// Parse the embedded versions file.
pub fn load_versions() -> Result<ContractVersions, serde_json::Error> {
    serde_json::from_str(VERSIONS_JSON)
}

/// Parse the embedded field catalog.
pub fn load_field_catalog() -> Result<FieldCatalog, serde_json::Error> {
    serde_json::from_str(FIELD_CATALOG_JSON)
}

/// Parse the embedded mint decimals catalog.
pub fn load_mint_decimals() -> Result<MintDecimalsCatalog, serde_json::Error> {
    serde_json::from_str(MINT_DECIMALS_JSON)
}

/// Parse the embedded source map.
pub fn load_source_map() -> Result<SourceMap, serde_json::Error> {
    serde_json::from_str(SOURCE_MAP_JSON)
}

/// Parse the embedded value semantics.
pub fn load_value_semantics() -> Result<ValueSemantics, serde_json::Error> {
    serde_json::from_str(VALUE_SEMANTICS_JSON)
}

static VERSIONS: OnceLock<ContractVersions> = OnceLock::new();
static FIELD_CATALOG: OnceLock<FieldCatalog> = OnceLock::new();
static SOURCE_MAP: OnceLock<SourceMap> = OnceLock::new();
static VALUE_SEMANTICS: OnceLock<ValueSemantics> = OnceLock::new();
static MINT_DECIMALS: OnceLock<MintDecimalsCatalog> = OnceLock::new();

/// Cached versions contract; embedded JSON is validated by the contract test.
pub fn versions() -> &'static ContractVersions {
    VERSIONS.get_or_init(|| load_versions().expect("embedded versions contract must parse"))
}

/// Cached field catalog; embedded JSON is validated by the contract test.
pub fn field_catalog() -> &'static FieldCatalog {
    FIELD_CATALOG.get_or_init(|| load_field_catalog().expect("embedded field catalog must parse"))
}

/// Cached mint decimals catalog; embedded JSON is validated by the contract test.
pub fn mint_decimals() -> &'static MintDecimalsCatalog {
    MINT_DECIMALS
        .get_or_init(|| load_mint_decimals().expect("embedded mint decimals catalog must parse"))
}

/// Cached source map; embedded JSON is validated by the contract test.
pub fn source_map() -> &'static SourceMap {
    SOURCE_MAP.get_or_init(|| load_source_map().expect("embedded source map must parse"))
}

/// Cached value semantics; embedded JSON is validated by the contract test.
pub fn value_semantics() -> &'static ValueSemantics {
    VALUE_SEMANTICS
        .get_or_init(|| load_value_semantics().expect("embedded value semantics must parse"))
}
