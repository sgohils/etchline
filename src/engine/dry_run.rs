use super::{Engine, read_snapshot};
use crate::model::Result;
use crate::ratsnest::{Ratsnest, metrics};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

impl Engine {
    pub(super) fn dry_run(&self, revision: u64, edits: Value, command: Value) -> Result<Value> {
        let project = read_snapshot(&self.project)?;
        project.check_head(revision)?;
        let before = project.board(revision)?;
        let mut after = before.clone();
        let outcome = self.evaluate_apply(&mut after, revision, edits, command)?;
        let old = metrics(&Ratsnest::new(before).nets());
        let new = metrics(&Ratsnest::new(&after).nets());
        let mut report = json!({
            "revision": revision,
            "dry_run": true,
            "changed": before != &after,
            "erc": issue_delta(crate::schematic::issues(before), crate::schematic::issues(&after))?,
            "drc": issue_delta(crate::geometry::check(before), crate::geometry::check(&after))?,
            "placement": issue_delta(
                crate::placement::courtyards(before).issues,
                crate::placement::courtyards(&after).issues
            )?,
            "ratsnest": {
                "before": old,
                "after": new,
                "connections_delta": new.connections as i64 - old.connections as i64,
                "estimated_remaining_delta_um": new.estimated_remaining_um as i64 - old.estimated_remaining_um as i64
            }
        });
        if let Some((unresolved, _, _)) = outcome.unresolved {
            report["unresolved"] = json!(unresolved);
        }
        Ok(report)
    }
}

fn issue_delta<T: Serialize>(before: Vec<T>, after: Vec<T>) -> Result<Value> {
    fn counts<T: Serialize>(issues: Vec<T>) -> Result<BTreeMap<String, usize>> {
        let mut counts = BTreeMap::new();
        for issue in issues {
            *counts.entry(serde_json::to_string(&issue)?).or_default() += 1;
        }
        Ok(counts)
    }

    fn difference(
        current: &BTreeMap<String, usize>,
        previous: &BTreeMap<String, usize>,
    ) -> Result<Vec<Value>> {
        let mut delta = Vec::new();
        for (issue, count) in current {
            let extra = count.saturating_sub(previous.get(issue).copied().unwrap_or(0));
            if extra != 0 {
                let issue: Value = serde_json::from_str(issue)?;
                delta.extend(std::iter::repeat_n(issue, extra));
            }
        }
        Ok(delta)
    }

    let (before_count, after_count) = (before.len(), after.len());
    let (before, after) = (counts(before)?, counts(after)?);
    Ok(json!({
        "before_count": before_count,
        "after_count": after_count,
        "added": difference(&after, &before)?,
        "removed": difference(&before, &after)?
    }))
}
