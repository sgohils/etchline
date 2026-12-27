use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct PadIdentity {
    part: String,
    library_revision: u32,
    generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClearanceWaiver {
    source_revision: u64,
    source_snapshot_id: String,
    pad: String,
    other: String,
    source_pad: PadIdentity,
    reviewer_note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Waivers {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pads: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    clearance: BTreeMap<String, ClearanceWaiver>,
}

impl Waivers {
    pub(crate) fn is_empty(&self) -> bool {
        self.clearance.is_empty() && self.pads.is_empty()
    }

    pub(crate) fn replace_pad(&mut self, pad: &str) -> Result<()> {
        if let Some(generation) = self.pads.get_mut(pad) {
            *generation = generation
                .checked_add(1)
                .ok_or("pad generation exhausted")?;
        }
        Ok(())
    }

    pub(crate) fn replace_component_pads(&mut self, component: &str) -> Result<()> {
        let pads = self
            .pads
            .keys()
            .filter(|pad| {
                pad.split_once('.')
                    .is_some_and(|(owner, _)| owner == component)
            })
            .cloned()
            .collect::<Vec<_>>();
        for pad in pads {
            self.replace_pad(&pad)?;
        }
        Ok(())
    }

    pub(crate) fn applies(&self, board: &Board, issue: &crate::geometry::Issue) -> bool {
        self.clearance.values().any(|waiver| {
            waiver.matches(issue)
                && identity(board, &waiver.pad).is_ok_and(|current| current == waiver.source_pad)
        })
    }

    pub(crate) fn review(
        &self,
        board: &Board,
        issues: &[crate::geometry::Issue],
    ) -> Option<serde_json::Value> {
        use serde_json::json;
        if self.clearance.is_empty() {
            return None;
        }
        let items = crate::geometry::items(board);
        let rows = self
            .clearance
            .iter()
            .map(|(id, waiver)| {
                let current = identity(board, &waiver.pad).ok();
                let finding = issues.iter().find(|issue| waiver.matches(issue));
                let status = if current.as_ref() != Some(&waiver.source_pad) {
                    "stale_replaced_pad"
                } else if finding.is_some() {
                    "applied"
                } else {
                    "finding_absent"
                };
                json!({"id":id,"waiver":waiver,"current_pad":current,
                "status":status,"finding":finding,"rule":"clearance",
                "measurement":clearance_measurement(board,&items,&waiver.pad,&waiver.other)})
            })
            .collect::<Vec<_>>();
        Some(json!(rows))
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (key, waiver) in &self.clearance {
            id(key)?;
            if waiver.source_snapshot_id.len() != 64
                || !waiver
                    .source_snapshot_id
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                || waiver.pad == waiver.other
                || !self.pads.contains_key(&waiver.pad)
                || waiver.other.trim().is_empty()
                || waiver.reviewer_note.trim().is_empty()
                || waiver.reviewer_note.len() > 1024
            {
                return Err("invalid saved pad clearance waiver".into());
            }
        }
        Ok(())
    }

    pub(crate) fn record(&mut self, key: String, waiver: ClearanceWaiver) -> Result<()> {
        if self.clearance.contains_key(&key) {
            return Err(format!("clearance waiver {key} already exists").into());
        }
        self.pads.entry(waiver.pad.clone()).or_default();
        self.clearance.insert(key, waiver);
        self.validate()
    }
}

impl ClearanceWaiver {
    fn matches(&self, issue: &crate::geometry::Issue) -> bool {
        issue.code == "clearance"
            && issue.items.len() == 2
            && issue.items.contains(&self.pad)
            && issue.items.contains(&self.other)
    }
}

pub(super) fn clearance_measurement(
    board: &Board,
    items: &[crate::geometry::Item<'_>],
    pad: &str,
    other: &str,
) -> Option<serde_json::Value> {
    let count = board.inner_copper_layers.len() + 2;
    let mut minimum = None::<f64>;
    let mut required = None::<f64>;
    for first in items.iter().filter(|item| item.id == pad) {
        for second in items.iter().filter(|item| item.id == other) {
            let limit = board.copper_clearance(first.net, second.net);
            for index in 0..count {
                let layer = crate::geometry::CopperLayer::at(index, count);
                if let Some((a, b)) = first
                    .copper_on_layer(layer)
                    .zip(second.copper_on_layer(layer))
                {
                    let gap = a.gap(b);
                    if minimum.is_none_or(|previous| gap < previous) {
                        minimum = Some(gap);
                        required = Some(limit);
                    }
                }
            }
        }
    }
    Some(serde_json::json!({"actual_um":minimum?,"minimum_um":required?}))
}

fn identity(board: &Board, pad: &str) -> Result<PadIdentity> {
    board.pad(pad)?;
    let (component, _) = pad.split_once('.').ok_or("use COMPONENT.PAD")?;
    let component = &board.components[component];
    Ok(PadIdentity {
        part: component.part.clone(),
        library_revision: component.library_revision,
        generation: board.drc_waivers.pads.get(pad).copied().unwrap_or_default(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClearanceApproval {
    id: String,
    source_revision: u64,
    pad: String,
    other: String,
    reviewer_note: String,
}

impl ClearanceApproval {
    pub(crate) fn apply(self, project: &mut crate::project::Project, revision: u64) -> Result<()> {
        project.check_head(revision)?;
        id(&self.id)?;
        let source = project.board(self.source_revision)?;
        let source_pad = identity(source, &self.pad).map_err(|error| {
            format!(
                "cannot waive pad {} at source revision {}: {error}",
                self.pad, self.source_revision
            )
        })?;
        if self.pad == self.other
            || !crate::geometry::check(source).iter().any(|issue| {
                issue.code == "clearance"
                    && issue.items.len() == 2
                    && issue.items.contains(&self.pad)
                    && issue.items.contains(&self.other)
            })
        {
            return Err(format!(
                "no matching clearance finding for {} and {} at source revision {}",
                self.pad, self.other, self.source_revision
            )
            .into());
        }
        let waiver = ClearanceWaiver {
            source_revision: self.source_revision,
            source_snapshot_id: crate::project::snapshot_digest(source)?,
            pad: self.pad,
            other: self.other,
            source_pad,
            reviewer_note: self.reviewer_note,
        };
        project.apply(revision, |board| board.drc_waivers.record(self.id, waiver))?;
        Ok(())
    }
}
