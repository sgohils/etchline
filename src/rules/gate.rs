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
    pub(crate) fn evaluate(
        &self,
        board: &crate::model::Board,
        issues: &[crate::geometry::Issue],
    ) -> Result<Value> {
        let mut rows = Vec::new();
        let mut excluded = Vec::new();
        let mut blockers = 0;
        let items = crate::geometry::items(board);
        for (finding_id, finding) in crate::geometry::identify_findings(issues)? {
            let mut row = serde_json::to_value(finding)?;
            row["finding_id"] = json!(finding_id);
            if let Some(measurement) = measurement(board, &items, finding) {
                row["measurement"] = measurement;
            }
            if self.excluded_codes.contains(finding.code) {
                row["decision"] = json!("profile_exclusion");
                row["severity"] = json!("excluded");
                excluded.push(row);
            } else if self.advisory_codes.contains(finding.code) {
                row["decision"] = json!("profile_advisory");
                row["severity"] = json!("advisory");
                rows.push(row);
            } else {
                row["decision"] = json!("blocking_default");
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

fn measurement(
    board: &crate::model::Board,
    items: &[crate::geometry::Item<'_>],
    finding: &crate::geometry::Issue,
) -> Option<Value> {
    if let (Some(actual), Some(minimum)) = (finding.actual_um, finding.limit_um) {
        return Some(json!({"units":"um","actual_um":actual,"minimum_um":minimum}));
    }
    match (finding.code, finding.items.as_slice()) {
        ("clearance", [first, second]) => {
            let mut distance = super::waivers::clearance_measurement(board, items, first, second)?;
            distance["units"] = json!("um");
            Some(distance)
        }
        ("board_edge", [object]) => {
            let bounds = board.outline?;
            let gap = items
                .iter()
                .filter(|item| &item.id == object)
                .flat_map(|item| item.lands())
                .map(|land| crate::geometry::edge_clearance(land, bounds, board.profile.as_ref()))
                .reduce(f64::min)?;
            Some(json!({"units":"um","actual_um":gap,"minimum_um":crate::model::EDGE}))
        }
        _ => None,
    }
}
