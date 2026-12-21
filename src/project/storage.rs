use super::{DEDUPLICATED_SNAPSHOT_FORMAT, Project, Revision, snapshot_digest};
use crate::model::{Board, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser::SerializeStruct};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct StoredProject {
    format: u32,
    head: u64,
    revisions: Vec<StoredRevision>,
    checkpoints: BTreeMap<String, u64>,
    snapshots: Option<BTreeMap<String, Board>>,
}

#[derive(Deserialize)]
struct StoredRevision {
    parent: Option<u64>,
    board: Option<Board>,
    snapshot_id: Option<String>,
}

#[derive(Serialize)]
struct SnapshotRevision {
    parent: Option<u64>,
    snapshot_id: String,
}

impl Serialize for Project {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let deduplicated = self.format == DEDUPLICATED_SNAPSHOT_FORMAT;
        let mut stored =
            serializer.serialize_struct("Project", if deduplicated { 5 } else { 4 })?;
        stored.serialize_field("format", &self.format)?;
        stored.serialize_field("head", &self.head)?;
        if deduplicated {
            let mut snapshots = BTreeMap::new();
            let mut links = Vec::with_capacity(self.revisions.len());
            for revision in &self.revisions {
                let snapshot_id =
                    snapshot_digest(&revision.board).map_err(serde::ser::Error::custom)?;
                snapshots
                    .entry(snapshot_id.clone())
                    .or_insert(&revision.board);
                links.push(SnapshotRevision {
                    parent: revision.parent,
                    snapshot_id,
                });
            }
            stored.serialize_field("revisions", &links)?;
            stored.serialize_field("checkpoints", &self.checkpoints)?;
            stored.serialize_field("snapshots", &snapshots)?;
        } else {
            stored.serialize_field("revisions", &self.revisions)?;
            stored.serialize_field("checkpoints", &self.checkpoints)?;
        }
        stored.end()
    }
}

impl<'de> Deserialize<'de> for Project {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let stored = StoredProject::deserialize(deserializer)?;
        let snapshots = match (
            stored.format == DEDUPLICATED_SNAPSHOT_FORMAT,
            stored.snapshots,
        ) {
            (true, Some(snapshots)) => Some(snapshots),
            (false, None) => None,
            _ => {
                return Err(de::Error::custom(
                    "Project format does not match its snapshot storage",
                ));
            }
        };
        if let Some(snapshots) = &snapshots {
            for (id, board) in snapshots {
                if snapshot_digest(board).map_err(de::Error::custom)? != *id {
                    return Err(de::Error::custom(format!(
                        "Board snapshot {id} does not match its content"
                    )));
                }
            }
        }
        let revisions = stored
            .revisions
            .into_iter()
            .map(|revision| {
                let board = match (&snapshots, revision.board, revision.snapshot_id) {
                    (Some(snapshots), None, Some(id)) => snapshots
                        .get(&id)
                        .cloned()
                        .ok_or_else(|| de::Error::custom(format!("Missing board snapshot {id}")))?,
                    (None, Some(board), None) => board,
                    _ => {
                        return Err(de::Error::custom(
                            "Revision does not match project snapshot storage",
                        ));
                    }
                };
                Ok(Revision {
                    parent: revision.parent,
                    board,
                })
            })
            .collect::<std::result::Result<Vec<_>, D::Error>>()?;
        Ok(Self {
            format: stored.format,
            head: stored.head,
            revisions,
            checkpoints: stored.checkpoints,
            descendants: OnceLock::new(),
        })
    }
}

impl Project {
    pub(crate) fn save_deduplicated_copy(mut self, destination: &Path) -> Result<()> {
        self.format = DEDUPLICATED_SNAPSHOT_FORMAT;
        super::publish_fresh_checked(
            destination,
            |writer| {
                serde_json::to_writer(writer, &self)?;
                Ok(())
            },
            |pending| Self::read(pending).map(|_| ()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn snapshot_reference_validation_preserves_the_previous_project() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "etchline-snapshot-reference-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("live.etch");
        Project::default().save_deduplicated_copy(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut dangling: serde_json::Value = serde_json::from_slice(&original).unwrap();
        dangling["revisions"][0]["snapshot_id"] = serde_json::json!("unknown-snapshot");
        let mut mismatched: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let id = mismatched["revisions"][0]["snapshot_id"]
            .as_str()
            .unwrap()
            .to_owned();
        mismatched["snapshots"][id]["thickness_um"] = serde_json::json!(1800);
        for (corrupt, expected) in [
            (dangling, "Missing board snapshot"),
            (mismatched, "does not match its content"),
        ] {
            let error = super::super::write_atomic_checked(
                &path,
                |file| {
                    serde_json::to_writer(file, &corrupt)?;
                    Ok(())
                },
                |pending| Project::read(pending).map(|_| ()),
            )
            .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert!(!directory.join("live.etch.pending").exists());
        }
        assert_eq!(Project::read(&path).unwrap().head(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
