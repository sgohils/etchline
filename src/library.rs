use crate::model::{Footprint, Result, id};
use crate::schematic::Definition;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

mod catalog;
pub(crate) mod review;
pub use catalog::{Catalog, PackConflicts};
mod compare;
pub use compare::{
    Compatibility, InventoryChange, InventoryStatus, ModelChange, PadChange, PadField, PinChange,
    RevisionComparison,
};
mod dependencies;
pub use dependencies::{Dependency, DependencyAudit, DependencyManifest, Drift};
mod model;
pub(crate) use model::read_model_text;
pub use model::{Model, ModelFormat};
mod pack;
mod project_models;
pub(crate) use project_models::{ImportedModels, ModelTransform};
mod project;
mod upgrade;
pub(crate) mod validate;
pub use upgrade::{Consumer, ConsumerState, PinMapping, UpgradePreview};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub namespace: String,
    pub part: String,
    pub revision: u32,
}

impl Key {
    pub fn validate(&self) -> Result<()> {
        id(&self.namespace)?;
        id(&self.part)?;
        if self.revision == 0 {
            return Err("library revision must be positive".into());
        }
        Ok(())
    }

    pub fn qualified(&self) -> String {
        format!("{}:{}", self.namespace, self.part)
    }

    pub fn parse(part: &str, revision: u32) -> Result<Self> {
        let (namespace, part) = part.split_once(':').ok_or("use NAMESPACE:PART")?;
        let key = Self {
            namespace: namespace.into(),
            part: part.into(),
            revision,
        };
        key.validate()?;
        Ok(key)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}@{}", self.namespace, self.part, self.revision)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    #[default]
    Unverified,
    SourceChecked,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    #[default]
    Active,
    Retired,
    Obsolete,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub document: String,
    pub revision: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Metadata {
    pub manufacturer_part_number: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manufacturer_aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplier_sku: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_height_um: Option<i32>,
    pub package: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ratings: BTreeMap<String, Rating>,
    #[serde(default, skip_serializing_if = "is_active")]
    pub lifecycle: Lifecycle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_family: Option<String>,
    pub electrical: BTreeMap<String, String>,
    pub verification: Verification,
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualification: Option<Qualification>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replacements: Vec<ReplacementCandidate>,
}

/// A catalog rating keeps the supplied integer magnitude and unit verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rating {
    pub value: i64,
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance_ppm: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementCandidate {
    pub key: Key,
    pub reason: String,
    pub package_compatible: Option<bool>,
    pub pin_compatible: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub electrical_differences: Vec<String>,
}

fn is_active(lifecycle: &Lifecycle) -> bool {
    *lifecycle == Lifecycle::Active
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Qualification {
    pub drawing: Source,
    pub footprint_revision: u32,
    pub reviewer: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub permitted_package_families: std::collections::BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub key: Key,
    pub footprint_units: FootprintUnits,
    pub footprint: Footprint,
    pub(crate) symbol: Definition,
    pub metadata: Metadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QualificationFinding {
    pub code: String,
    pub status: String,
    pub message: String,
    pub action: String,
}

impl Part {
    /// Returns whether an exact manufacturer ordering code or explicitly approved alias matches.
    pub fn matches_manufacturer_part_number(&self, query: &str) -> bool {
        let query = normalize_ordering_code(query);
        !query.is_empty()
            && self
                .metadata
                .manufacturer_part_number
                .iter()
                .chain(&self.metadata.manufacturer_aliases)
                .any(|code| normalize_ordering_code(code) == query)
    }

    /// Reports absent qualification evidence separately from proven incompatibilities.
    pub fn qualification_findings(&self) -> Vec<QualificationFinding> {
        let mut findings = Vec::new();
        if self.metadata.qualification.is_none() {
            findings.push(QualificationFinding {
                code: "missing_drawing".into(),
                status: "missing_evidence".into(),
                message: "no qualification drawing is attached to this part revision".into(),
                action: "attach and review the manufacturer drawing for this footprint revision"
                    .into(),
            });
        }
        for replacement in &self.metadata.replacements {
            if replacement.pin_compatible == Some(false) {
                findings.push(QualificationFinding {
                    code: "pin_incompatibility".into(),
                    status: "failed_rule".into(),
                    message: format!(
                        "replacement {} is explicitly marked pin-incompatible",
                        replacement.key
                    ),
                    action: "do not substitute this part without an approved pin remap".into(),
                });
            }
        }
        findings
    }
}

fn normalize_ordering_code(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum FootprintUnits {
    #[serde(rename = "um")]
    Micrometers,
}
