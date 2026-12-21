use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Seek};

#[derive(Debug, Deserialize)]
struct ProjectTopology {
    head: u64,
    revisions: Vec<RevisionLink>,
    #[serde(default)]
    checkpoints: BTreeMap<String, u64>,
    #[serde(default)]
    snapshots: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct RevisionLink {
    parent: Option<u64>,
    #[serde(default)]
    board: serde_json::Value,
    snapshot_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AncestryIssue {
    OutOfRangeParent { revision: u64, parent: u64 },
    ForwardParent { revision: u64, parent: u64 },
    Cycle { revisions: Vec<u64> },
    DanglingCheckpoint { name: String, revision: u64 },
    InvalidBoard { revision: u64, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AncestryAudit {
    pub head: u64,
    pub revision_count: usize,
    pub checkpoints: BTreeMap<String, u64>,
    pub issues: Vec<AncestryIssue>,
}

/// Audit saved history without requiring a successful project open.
pub fn audit_reader(reader: impl Read) -> Result<AncestryAudit, serde_json::Error> {
    let project: ProjectTopology = serde_json::from_reader(reader)?;
    let parents: Vec<_> = project.revisions.iter().map(|entry| entry.parent).collect();
    let mut audit = audit_links(project.head, &parents, project.checkpoints);
    for (revision, entry) in project.revisions.into_iter().enumerate() {
        let payload = if let Some(id) = &entry.snapshot_id {
            let Some(saved) = project.snapshots.get(id) else {
                audit.issues.push(AncestryIssue::InvalidBoard {
                    revision: revision as u64,
                    message: format!("Missing board snapshot {id}"),
                });
                continue;
            };
            saved.clone()
        } else {
            entry.board
        };
        if let Err(message) = validate_board(payload, entry.snapshot_id.as_deref()) {
            audit.issues.push(AncestryIssue::InvalidBoard {
                revision: revision as u64,
                message,
            });
        }
    }
    Ok(audit)
}

#[cfg(test)]
thread_local! {
    pub(super) static AUDIT_BOARD_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn validate_board(payload: Value, snapshot_id: Option<&str>) -> Result<(), String> {
    #[cfg(test)]
    AUDIT_BOARD_DECODES.with(|count| count.set(count.get() + 1));
    let mut board =
        serde_json::from_value::<super::Board>(payload).map_err(|error| error.to_string())?;
    if let Some(id) = snapshot_id {
        let hash = super::snapshot_digest(&board).map_err(|error| error.to_string())?;
        if hash != id {
            return Err("Snapshot identifier does not match its board payload".into());
        }
    }
    super::normalize_legacy_pour(&mut board)
        .and_then(|()| super::validate_saved_board(&board))
        .map_err(|error| error.to_string())
}

#[derive(Deserialize)]
struct AuditHeader {
    head: u64,
    revisions: Vec<AuditLink>,
    #[serde(default)]
    checkpoints: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct AuditLink {
    parent: Option<u64>,
    snapshot_id: Option<String>,
}

/// Audit every ancestry link and decode only the requested board payload.
pub(crate) fn audit_selected(
    mut reader: impl Read + Seek,
    revision: u64,
) -> crate::model::Result<AncestryAudit> {
    let project: AuditHeader = serde_json::from_reader(&mut reader)?;
    let index = usize::try_from(revision)?;
    let entry = project
        .revisions
        .get(index)
        .ok_or_else(|| format!("unknown revision {revision}"))?;
    let parents: Vec<_> = project
        .revisions
        .iter()
        .map(|revision| revision.parent)
        .collect();
    let mut audit = audit_links(project.head, &parents, project.checkpoints);
    reader.rewind()?;
    let mut reader = serde_json::Deserializer::from_reader(reader);
    let snapshot = entry.snapshot_id.as_deref();
    let payload = Selection { index, snapshot }.deserialize(&mut reader)?;
    reader.end()?;
    let validation = payload
        .ok_or_else(|| "Missing selected board payload".to_owned())
        .and_then(|payload| validate_board(payload, snapshot));
    if let Err(message) = validation {
        audit
            .issues
            .push(AncestryIssue::InvalidBoard { revision, message });
    }
    Ok(audit)
}

struct Selection<'a> {
    index: usize,
    snapshot: Option<&'a str>,
}

impl<'de> DeserializeSeed<'de> for Selection<'_> {
    type Value = Option<Value>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Selection<'_> {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an Etchline project object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut payload = None;
        while let Some(field) = map.next_key::<String>()? {
            match (field.as_str(), self.snapshot) {
                ("revisions", None) => {
                    payload = map.next_value_seed(RevisionSelection(self.index))?
                }
                ("snapshots", Some(id)) => payload = map.next_value_seed(SnapshotSelection(id))?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(payload)
    }
}

struct RevisionSelection(usize);

impl<'de> DeserializeSeed<'de> for RevisionSelection {
    type Value = Option<Value>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for RevisionSelection {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a revision array")
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        #[derive(Deserialize)]
        struct BoardEntry {
            board: Option<Value>,
        }
        for _ in 0..self.0 {
            if seq.next_element::<IgnoredAny>()?.is_none() {
                return Ok(None);
            }
        }
        let selected = seq
            .next_element::<BoardEntry>()?
            .and_then(|entry| entry.board);
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(selected)
    }
}

struct SnapshotSelection<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for SnapshotSelection<'_> {
    type Value = Option<Value>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for SnapshotSelection<'_> {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a board snapshot map")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut selected = None;
        while let Some(key) = map.next_key::<String>()? {
            if key == self.0 {
                if selected.is_some() {
                    return Err(de::Error::custom("duplicate selected board snapshot"));
                }
                selected = Some(map.next_value()?);
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(selected)
    }
}

fn audit_links(
    head: u64,
    parents: &[Option<u64>],
    checkpoints: BTreeMap<String, u64>,
) -> AncestryAudit {
    let count = parents.len();
    let mut issues = Vec::new();
    for (revision, &parent) in parents.iter().enumerate() {
        if let Some(parent) = parent {
            if parent >= count as u64 {
                issues.push(AncestryIssue::OutOfRangeParent {
                    revision: revision as u64,
                    parent,
                });
            } else if parent >= revision as u64 {
                issues.push(AncestryIssue::ForwardParent {
                    revision: revision as u64,
                    parent,
                });
            }
        }
    }

    for (name, revision) in &checkpoints {
        if usize::try_from(*revision).map_or(true, |index| index >= count) {
            issues.push(AncestryIssue::DanglingCheckpoint {
                name: name.clone(),
                revision: *revision,
            });
        }
    }

    let mut globally_done = vec![false; count];
    let mut position = vec![None; count];
    let mut cycles = Vec::new();
    for start in 0..count {
        if globally_done[start] {
            continue;
        }
        // Clear only the previous path's marks; allocate the position table once.
        let mut path = Vec::new();
        let mut current = start;
        loop {
            if globally_done[current] {
                break;
            }
            if let Some(cycle_start) = position[current] {
                let mut cycle = path[cycle_start..].to_vec();
                cycle.sort_unstable();
                cycles.push(cycle);
                break;
            }
            position[current] = Some(path.len());
            path.push(current);
            let Some(parent) = parents[current] else {
                break;
            };
            let Ok(next) = usize::try_from(parent) else {
                break;
            };
            if next >= count {
                break;
            }
            current = next;
        }
        for revision in path {
            globally_done[revision] = true;
            position[revision] = None;
        }
    }
    cycles.sort();
    for revisions in cycles {
        issues.push(AncestryIssue::Cycle {
            revisions: revisions
                .into_iter()
                .map(|revision| revision as u64)
                .collect(),
        });
    }
    AncestryAudit {
        head,
        revision_count: count,
        checkpoints: checkpoints
            .into_iter()
            .filter(|(_, revision)| usize::try_from(*revision).is_ok_and(|index| index < count))
            .collect(),
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audit(parents: &[Option<u64>]) -> AncestryAudit {
        audit_links(
            parents.len().saturating_sub(1) as u64,
            parents,
            BTreeMap::new(),
        )
    }

    #[test]
    fn clean_history_validates_boards() {
        let board = serde_json::to_value(super::super::Board::default()).unwrap();
        let json = serde_json::json!({"head":2,"revisions":[{"parent":null,"board":board},{"parent":0,"board":serde_json::to_value(super::super::Board::default()).unwrap()},{"parent":1,"board":serde_json::to_value(super::super::Board::default()).unwrap()}]});
        let result = audit_reader(json.to_string().as_bytes()).unwrap();
        assert_eq!(
            result,
            AncestryAudit {
                head: 2,
                revision_count: 3,
                checkpoints: BTreeMap::new(),
                issues: vec![]
            }
        );
    }

    #[test]
    fn cycle_is_reported_once_when_reached_from_another_revision() {
        assert_eq!(
            audit(&[None, Some(2), Some(1), Some(0)]).issues,
            vec![
                AncestryIssue::ForwardParent {
                    revision: 1,
                    parent: 2
                },
                AncestryIssue::Cycle {
                    revisions: vec![1, 2]
                }
            ]
        );
    }

    #[test]
    fn self_cycle_is_reported() {
        assert_eq!(
            audit(&[Some(0)]).issues,
            vec![
                AncestryIssue::ForwardParent {
                    revision: 0,
                    parent: 0
                },
                AncestryIssue::Cycle { revisions: vec![0] }
            ]
        );
    }

    #[test]
    fn forward_parent_is_distinct_from_out_of_range() {
        assert_eq!(
            audit(&[None, Some(2), Some(99)]).issues,
            vec![
                AncestryIssue::ForwardParent {
                    revision: 1,
                    parent: 2
                },
                AncestryIssue::OutOfRangeParent {
                    revision: 2,
                    parent: 99
                }
            ]
        );
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    #[test]
    fn reports_dangling_checkpoints_and_preserves_valid_targets() {
        let board = serde_json::to_value(super::super::Board::default()).unwrap();
        let json = serde_json::json!({"head":2,"revisions":[
            {"parent":null,"board":board.clone()}, {"parent":0,"board":board.clone()}, {"parent":1,"board":board}
        ],"checkpoints":{"kept":1,"lost":3}});
        let result = audit_reader(json.to_string().as_bytes()).unwrap();
        assert_eq!(result.checkpoints, BTreeMap::from([("kept".to_owned(), 1)]));
        assert_eq!(
            result.issues,
            vec![AncestryIssue::DanglingCheckpoint {
                name: "lost".to_owned(),
                revision: 3
            }]
        );
    }

    #[test]
    fn empty_history_reports_all_checkpoints_as_dangling() {
        let json = br#"{"head":0,"revisions":[],"checkpoints":{"alpha":0,"beta":9}}"#;
        let result = audit_reader(&json[..]).unwrap();
        assert_eq!(result.revision_count, 0);
        assert!(result.checkpoints.is_empty());
        assert_eq!(
            result.issues,
            vec![
                AncestryIssue::DanglingCheckpoint {
                    name: "alpha".to_owned(),
                    revision: 0
                },
                AncestryIssue::DanglingCheckpoint {
                    name: "beta".to_owned(),
                    revision: 9
                },
            ]
        );
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;

    #[test]
    fn reports_invalid_older_board_even_when_head_is_valid() {
        let mut old = serde_json::to_value(super::super::Board::default()).unwrap();
        old["thickness_um"] = serde_json::json!(1);
        let current = serde_json::to_value(super::super::Board::default()).unwrap();
        let json = serde_json::json!({"head":1,"revisions":[
            {"parent":null,"board":old}, {"parent":0,"board":current}
        ]});
        let audit = audit_reader(json.to_string().as_bytes()).unwrap();
        assert!(
            audit
                .issues
                .iter()
                .any(|issue| matches!(issue, AncestryIssue::InvalidBoard { revision: 0, .. }))
        );
    }
}

#[cfg(test)]
#[test]
fn identifies_bad_pad_in_an_older_revision() {
    use super::Project;
    use crate::model::{Edit, edit};

    let mut project = Project::default();
    project.apply(0, |board| {
        let placement: Edit = serde_json::from_str(
            r#"{"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[9,5],"rotation":0,"side":"top"}"#,
        )?;
        edit(board, placement, crate::parts::get)
    }).unwrap();
    project.undo(1).unwrap();
    let mut saved = serde_json::to_value(project).unwrap();
    saved["revisions"][1]["board"]["components"]["R1"]["pads"]["1"]["drill_offset"] =
        serde_json::json!([10, 0]);
    let bytes = serde_json::to_vec(&saved).unwrap();
    let report = audit_reader(bytes.as_slice()).unwrap();
    assert_eq!(report.head, 2);
    assert!(
        matches!(
            report.issues.as_slice(),
            [AncestryIssue::InvalidBoard { revision: 1, message }]
                if message.contains("R1/1") && message.contains("offset drill")
        ),
        "{:?}",
        report.issues
    );
}
