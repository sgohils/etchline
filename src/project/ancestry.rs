use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;

#[derive(Debug, Deserialize)]
struct ProjectTopology {
    head: u64,
    revisions: Vec<RevisionLink>,
    #[serde(default)]
    checkpoints: BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
struct RevisionLink {
    parent: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AncestryIssue {
    OutOfRangeParent { revision: u64, parent: u64 },
    ForwardParent { revision: u64, parent: u64 },
    Cycle { revisions: Vec<u64> },
    DanglingCheckpoint { name: String, revision: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AncestryAudit {
    pub head: u64,
    pub revision_count: usize,
    pub checkpoints: BTreeMap<String, u64>,
    pub issues: Vec<AncestryIssue>,
}

/// Read only topology fields from any buffered or unbuffered reader.
pub fn audit_reader(reader: impl Read) -> Result<AncestryAudit, serde_json::Error> {
    let project: ProjectTopology = serde_json::from_reader(reader)?;
    Ok(audit_links(
        project.head,
        &project.revisions,
        project.checkpoints,
    ))
}

fn audit_links(
    head: u64,
    revisions: &[RevisionLink],
    checkpoints: BTreeMap<String, u64>,
) -> AncestryAudit {
    let count = revisions.len();
    let mut issues = Vec::new();
    for (revision, entry) in revisions.iter().enumerate() {
        if let Some(parent) = entry.parent {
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
            let Some(parent) = revisions[current].parent else {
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
        let revisions: Vec<RevisionLink> = parents
            .iter()
            .map(|parent| RevisionLink { parent: *parent })
            .collect();
        audit_links(
            parents.len().saturating_sub(1) as u64,
            &revisions,
            BTreeMap::new(),
        )
    }

    #[test]
    fn clean_history_ignores_board_payload() {
        let json = br#"{"head":2,"revisions":[{"parent":null,"board":{"anything":[1,2]}},{"parent":0,"board":"ignored"},{"parent":1,"board":false}]}"#;
        let result = audit_reader(&json[..]).unwrap();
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
        let json = br#"{"head":2,"revisions":[{"parent":null},{"parent":0},{"parent":1}],"checkpoints":{"kept":1,"lost":3}}"#;
        let result = audit_reader(&json[..]).unwrap();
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
