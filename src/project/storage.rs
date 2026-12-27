use super::{DEDUPLICATED_SNAPSHOT_FORMAT, Project, Revision, snapshot_digest};
use crate::model::{Board, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser::SerializeStruct};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

#[derive(Deserialize)]
struct StoredProject {
    format: u32,
    head: u64,
    revisions: Vec<StoredRevision>,
    checkpoints: BTreeMap<String, u64>,
    snapshots: Option<SnapshotMap>,
    #[serde(default)]
    annotations: BTreeMap<u64, super::annotations::Annotation>,
}

pub(super) const DUPLICATE_SNAPSHOT_MESSAGE: &str = "duplicate board snapshot key";

struct SnapshotMap(BTreeMap<String, DecodedSnapshot>);

impl<'de> Deserialize<'de> for SnapshotMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct SnapshotVisitor;

        impl<'de> de::Visitor<'de> for SnapshotVisitor {
            type Value = SnapshotMap;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a native board snapshot map with unique keys")
            }

            fn visit_map<M: de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                use std::collections::btree_map::Entry;
                let mut snapshots = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    match snapshots.entry(key) {
                        Entry::Vacant(entry) => {
                            entry.insert(map.next_value()?);
                        }
                        Entry::Occupied(entry) => {
                            return Err(de::Error::custom(format!(
                                "{DUPLICATE_SNAPSHOT_MESSAGE} {:?}",
                                entry.key()
                            )));
                        }
                    }
                }
                Ok(SnapshotMap(snapshots))
            }
        }

        deserializer.deserialize_map(SnapshotVisitor)
    }
}

const NATIVE_JSON_DEPTH_LIMIT: usize = 128;

pub(super) struct BoundedNativeJson<R> {
    input: R,
    depth: usize,
    quoted: bool,
    escaped: bool,
}

impl<R> BoundedNativeJson<R> {
    pub(super) fn new(input: R) -> Self {
        Self {
            input,
            depth: 0,
            quoted: false,
            escaped: false,
        }
    }
}

impl<R: std::io::Read> std::io::Read for BoundedNativeJson<R> {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let read = self.input.read(output)?;
        for &byte in &output[..read] {
            if self.escaped {
                self.escaped = false;
            } else if self.quoted {
                match byte {
                    b'\\' => self.escaped = true,
                    b'"' => self.quoted = false,
                    _ => {}
                }
            } else {
                match byte {
                    b'"' => self.quoted = true,
                    b'{' | b'[' => {
                        self.depth += 1;
                        if self.depth > NATIVE_JSON_DEPTH_LIMIT {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "native project JSON nesting exceeds {NATIVE_JSON_DEPTH_LIMIT} levels"
                                ),
                            ));
                        }
                    }
                    b'}' | b']' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        Ok(read)
    }
}

struct DecodedSnapshot(Board);

#[cfg(test)]
thread_local! {
    static SNAPSHOT_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'de> Deserialize<'de> for DecodedSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let board = Board::deserialize(deserializer)?;
        #[cfg(test)]
        SNAPSHOT_DECODES.with(|counter| counter.set(counter.get() + 1));
        Ok(Self(board))
    }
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
        let fields = 4 + usize::from(deduplicated) + usize::from(!self.annotations.is_empty());
        let mut stored = serializer.serialize_struct("Project", fields)?;
        stored.serialize_field("format", &self.format)?;
        stored.serialize_field("head", &self.head)?;
        if deduplicated {
            let mut snapshots = BTreeMap::new();
            let mut identities = BTreeMap::<*const Board, String>::new();
            let mut links = Vec::with_capacity(self.revisions.len());
            for revision in &self.revisions {
                let snapshot_id = match identities.entry(Arc::as_ptr(&revision.board)) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let id =
                            snapshot_digest(&revision.board).map_err(serde::ser::Error::custom)?;
                        snapshots
                            .entry(id.clone())
                            .or_insert(revision.board.as_ref());
                        entry.insert(id).clone()
                    }
                };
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
        if !self.annotations.is_empty() {
            stored.serialize_field("annotations", &self.annotations)?;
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
            (true, Some(SnapshotMap(snapshots))) => Some(snapshots),
            (false, None) => None,
            _ => {
                return Err(de::Error::custom(
                    "Project format does not match its snapshot storage",
                ));
            }
        };
        let snapshots = snapshots
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|(id, DecodedSnapshot(mut board))| {
                        if snapshot_digest(&board).map_err(de::Error::custom)? != id {
                            return Err(de::Error::custom(format!(
                                "Board snapshot {id} does not match its content"
                            )));
                        }
                        super::normalize_legacy_pour(&mut board).map_err(de::Error::custom)?;
                        Ok((id, Arc::new(board)))
                    })
                    .collect::<std::result::Result<BTreeMap<_, _>, D::Error>>()
            })
            .transpose()?;
        let revisions = stored
            .revisions
            .into_iter()
            .map(|revision| {
                let board = match (&snapshots, revision.board, revision.snapshot_id) {
                    (Some(snapshots), None, Some(id)) => snapshots
                        .get(&id)
                        .cloned()
                        .ok_or_else(|| de::Error::custom(format!("Missing board snapshot {id}")))?,
                    (None, Some(board), None) => Arc::new(board),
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
        for (revision, annotation) in &stored.annotations {
            if *revision > stored.head {
                return Err(de::Error::custom(
                    "Annotation references an unknown revision",
                ));
            }
            annotation.validate().map_err(de::Error::custom)?;
        }
        Ok(Self {
            format: stored.format,
            head: stored.head,
            revisions,
            checkpoints: stored.checkpoints,
            electrical_contracts_cache: OnceLock::new(),
            descendants: OnceLock::new(),
            annotations: stored.annotations,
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
            |pending| {
                let mapping = (0..=self.head)
                    .map(|revision| (revision, revision))
                    .collect();
                self.verify_converted_annotations(&Project::read(pending)?, &mapping)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn lossless_snapshot_conversion_preserves_both_revision_annotations() {
        let dir = std::env::temp_dir().join(format!(
            "etchline-annotated-conversion-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut source = Project::default();
        source.apply(0, |_| Ok(())).unwrap();
        source
            .annotate(
                0,
                serde_json::from_value(serde_json::json!({
                    "title":"before","note":"first note","tags":["one"],
                }))
                .unwrap(),
            )
            .unwrap();
        source
            .annotate(
                1,
                serde_json::from_value(serde_json::json!({
                    "title":"after","note":"second note","tags":["two"],
                }))
                .unwrap(),
            )
            .unwrap();
        let packed = dir.join("packed.etch");
        let plain = dir.join("plain.etch");
        source.clone().save_deduplicated_copy(&packed).unwrap();
        let deduplicated = Project::read(&packed).unwrap();
        assert_eq!(deduplicated.format, DEDUPLICATED_SNAPSHOT_FORMAT);
        deduplicated.clone().save_minimum_copy(&plain).unwrap();
        let reopened = Project::read(&plain).unwrap();
        assert_ne!(reopened.format, DEDUPLICATED_SNAPSHOT_FORMAT);
        for revision in [0, 1] {
            assert_eq!(
                source.annotation(revision).unwrap(),
                deduplicated.annotation(revision).unwrap()
            );
            assert_eq!(
                source.annotation(revision).unwrap(),
                reopened.annotation(revision).unwrap()
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn placed_part_revisions_survive_shared_native_snapshots() {
        use crate::model::{Edit, edit};
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for (revision, diameter) in [(1, 0.8), (2, 1.2)] {
                    let define: Edit = serde_json::from_value(json!({
                        "op":"footprint","id":"local-resistor","revision":revision,
                        "description":format!("revision {revision}"),"source":"fixture",
                        "pads":{"1":{"at":[0,0],"diameter":diameter}},
                    }))?;
                    edit(board, define, |_, _| None)?;
                    let place: Edit = serde_json::from_value(json!({
                        "op":"place","id":format!("R{revision}"),"part":"local-resistor",
                        "library_revision":revision,"at":[5*revision,5],"rotation":0,"side":"top",
                    }))?;
                    edit(board, place, |_, _| None)?;
                }
                Ok(())
            })
            .unwrap();
        project.apply(1, |_| Ok(())).unwrap();
        project.format = DEDUPLICATED_SNAPSHOT_FORMAT;
        let packed = serde_json::to_vec(&project).unwrap();
        let saved = Project::from_reader(packed.as_slice()).unwrap();
        assert!(Arc::ptr_eq(
            &saved.entry(1).unwrap().board,
            &saved.entry(2).unwrap().board
        ));
        for revision in [1, 2] {
            let board = saved.board(revision).unwrap();
            for (part_revision, diameter) in [(1, 800), (2, 1200)] {
                let name = format!("R{part_revision}");
                let component = &board.components[&name];
                let footprint = board
                    .local_footprint(&component.part, component.library_revision)
                    .unwrap();
                assert_eq!(component.library_revision, part_revision);
                assert_eq!(footprint.pads["1"].diameter, diameter);
            }
        }
    }

    #[test]
    fn different_native_boards_cannot_share_one_stored_snapshot_key() {
        let initial = Board::default();
        let mut revised = initial.clone();
        revised.thickness_um = Some(1800);
        let initial_bytes = serde_json::to_string(&initial).unwrap();
        let revised_bytes = serde_json::to_string(&revised).unwrap();
        let snapshot_id = snapshot_digest(&initial).unwrap();
        let raw = format!(
            r#"{{"format":{DEDUPLICATED_SNAPSHOT_FORMAT},"head":0,"revisions":[{{"snapshot_id":"{snapshot_id}"}}],"checkpoints":{{}},"snapshots":{{"{snapshot_id}":{initial_bytes},"{snapshot_id}":{revised_bytes}}}}}"#
        );
        let error = Project::from_reader(raw.as_bytes())
            .unwrap_err()
            .to_string();
        let diagnostic: serde_json::Value = serde_json::from_str(&error).unwrap();
        assert_eq!(diagnostic["code"], "native_history_duplicate_snapshot");
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains(&format!("duplicate board snapshot key {snapshot_id:?}"))
        );
    }

    #[test]
    fn read_only_history_traversal_bounds_decoded_boards_and_retained_payload_bytes() {
        const REPEATS: u64 = 240;
        let directory =
            std::env::temp_dir().join(format!("etchline-history-budget-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("series.etch");
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.thickness_um = Some(1800);
                Ok(())
            })
            .unwrap();
        for revision in 1..=REPEATS {
            project.apply(revision, |_| Ok(())).unwrap();
        }
        project.save_deduplicated_copy(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let snapshots = saved["snapshots"].as_object().unwrap();
        assert_eq!(snapshots.len(), 2);
        let board_bytes: usize = snapshots
            .values()
            .map(|board| serde_json::to_vec(board).unwrap().len())
            .sum();
        let revisions = REPEATS as usize + 2;
        assert!(bytes.len() < board_bytes + 128 * revisions);

        SNAPSHOT_DECODES.with(|count| count.set(0));
        let metadata = super::super::metadata::read(&path, false).unwrap();
        assert_eq!(metadata["revisions"].as_array().unwrap().len(), revisions);
        assert!(serde_json::to_vec(&metadata).unwrap().len() < 64 * revisions);
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 0);
        super::super::ancestry::AUDIT_BOARD_DECODES.with(|count| count.set(0));
        let audit = super::super::audit_selected(std::io::Cursor::new(&bytes), 1).unwrap();
        assert!(audit.issues.is_empty());
        assert_eq!(audit.revision_count, revisions);
        assert_eq!(
            super::super::ancestry::AUDIT_BOARD_DECODES.with(|count| count.get()),
            1
        );
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 0);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn deduplicated_undo_and_checkpoint_decodes_depend_on_unique_boards() {
        let directory =
            std::env::temp_dir().join(format!("etchline-dedup-undo-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("history.etch");
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.thickness_um = Some(1600);
                Ok(())
            })
            .unwrap();
        project.checkpoint(1, "early".into()).unwrap();
        for revision in 1..=32 {
            project.apply(revision, |_| Ok(())).unwrap();
        }
        project
            .apply(33, |board| {
                board.thickness_um = Some(1800);
                Ok(())
            })
            .unwrap();
        project.save_deduplicated_copy(&path).unwrap();
        SNAPSHOT_DECODES.with(|count| count.set(0));
        let reopened = Project::read(&path).unwrap();
        assert!(Arc::ptr_eq(
            &reopened.entry(1).unwrap().board,
            &reopened.entry(33).unwrap().board
        ));
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 3);

        SNAPSHOT_DECODES.with(|count| count.set(0));
        super::super::with_project(&path, true, |project| project.undo(34)).unwrap();
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 6);

        SNAPSHOT_DECODES.with(|count| count.set(0));
        super::super::with_project(&path, true, |project| project.restore(35, "early")).unwrap();
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 6);

        SNAPSHOT_DECODES.with(|count| count.set(0));
        super::super::with_project(&path, true, |project| {
            project.undo(36)?;
            project.apply(37, |board| {
                board.thickness_um = Some(1900);
                Ok(())
            })
        })
        .unwrap();
        assert_eq!(SNAPSHOT_DECODES.with(|count| count.get()), 7);
        std::fs::remove_dir_all(directory).unwrap();
    }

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
