use crate::model::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    #[serde(default)]
    advisory_codes: BTreeSet<String>,
    #[serde(default)]
    excluded_codes: BTreeSet<String>,
}

impl Profile {
    pub(crate) fn evaluate(&self, issues: &[crate::geometry::Issue]) -> Result<Value> {
        let mut rows = Vec::new();
        let mut excluded = Vec::new();
        let mut blockers = 0;
        for (finding_id, finding) in crate::geometry::identify_findings(issues)? {
            let mut row = serde_json::to_value(finding)?;
            row["finding_id"] = json!(finding_id);
            if self.excluded_codes.contains(finding.code) {
                row["severity"] = json!("excluded");
                excluded.push(row);
            } else if self.advisory_codes.contains(finding.code) {
                row["severity"] = json!("advisory");
                rows.push(row);
            } else {
                row["severity"] = json!("blocking");
                blockers += 1;
                rows.push(row);
            }
        }
        Ok(
            json!({"ok":blockers==0,"blocking_count":blockers,"advisory_count":rows.len()-blockers,
            "findings":rows,"excluded":excluded}),
        )
    }
}
