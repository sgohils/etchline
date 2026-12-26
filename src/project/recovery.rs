use super::{
    Project,
    ancestry::{self, AncestryIssue},
    sibling,
};
use crate::model::Result;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn pending_paths(project: &Path) -> Result<Vec<PathBuf>> {
    let file_name = project.file_name().ok_or("project path has no file name")?;
    let prefix = sibling(Path::new(file_name), ".pending");
    let prefix = prefix.as_os_str().as_encoded_bytes();
    let parent = project
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut candidates = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(suffix) = name.as_encoded_bytes().strip_prefix(prefix) else {
            continue;
        };
        if recognized_suffix(suffix) && entry.file_type()?.is_file() {
            candidates.push(entry.path());
        }
    }
    candidates.sort();
    Ok(candidates)
}

fn recognized_suffix(suffix: &[u8]) -> bool {
    if suffix.is_empty() {
        return true;
    }
    let Some(numbered) = suffix
        .strip_prefix(b"-fresh-")
        .or_else(|| suffix.strip_prefix(b"-"))
    else {
        return false;
    };
    let mut fields = numbered.split(|&byte| byte == b'-');
    let digits = |field: &[u8]| !field.is_empty() && field.iter().all(u8::is_ascii_digit);
    fields.next().is_some_and(digits)
        && fields.next().is_some_and(digits)
        && fields.next().is_none()
}

#[derive(Default)]
struct PendingGroup {
    head: u64,
    checkpoints: std::collections::BTreeMap<String, u64>,
    source_names: Vec<String>,
}

pub(crate) fn pending_report(project: &Path) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let mut identical = std::collections::BTreeMap::<[u8; 32], PendingGroup>::new();
    let mut candidates = Vec::new();
    for path in pending_paths(project)? {
        let candidate = path
            .file_name()
            .expect("directory entry has a name")
            .to_string_lossy()
            .into_owned();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                candidates.push(
                    json!({"candidate":candidate,"status":"invalid","message":error.to_string()}),
                );
                continue;
            }
        };
        match Project::from_reader(bytes.as_slice()) {
            Ok(project) => {
                let digest: [u8; 32] = Sha256::digest(&bytes).into();
                identical
                    .entry(digest)
                    .or_insert_with(|| PendingGroup {
                        head: project.head(),
                        checkpoints: project.checkpoints().clone(),
                        source_names: Vec::new(),
                    })
                    .source_names
                    .push(candidate);
            }
            Err(error) => {
                let mut row =
                    json!({"candidate":candidate,"status":"invalid","message":error.to_string()});
                if let Some((readable, unusable)) = recovery_revision_status(&bytes) {
                    row["readable_revisions"] = json!(readable);
                    row["unusable_revisions"] = json!(unusable);
                }
                candidates.push(row);
            }
        }
    }
    for PendingGroup {
        head,
        checkpoints,
        mut source_names,
    } in identical.into_values()
    {
        source_names.sort();
        let mut result = json!({"candidate":source_names[0],"status":"readable","head":head});
        if !checkpoints.is_empty() {
            result["checkpoints"] = json!(checkpoints);
        }
        if source_names.len() > 1 {
            result["source_names"] = json!(source_names);
        }
        candidates.push(result);
    }
    candidates.sort_by(|left, right| left["candidate"].as_str().cmp(&right["candidate"].as_str()));
    Ok(json!({"candidates":candidates}))
}

fn recovery_revision_status(bytes: &[u8]) -> Option<(Vec<u64>, Vec<AncestryIssue>)> {
    let audit = ancestry::audit_reader(bytes).ok()?;
    let mut invalid = std::collections::BTreeSet::new();
    for issue in &audit.issues {
        let AncestryIssue::InvalidBoard { revision, .. } = issue else {
            return None;
        };
        invalid.insert(*revision);
    }
    if invalid.is_empty() {
        return None;
    }
    let readable = (0..audit.revision_count as u64)
        .filter(|revision| !invalid.contains(revision))
        .collect();
    Some((readable, audit.issues))
}

fn pending_candidate(project: &Path, candidate: &str) -> Result<PathBuf> {
    pending_paths(project)?
        .into_iter()
        .find(|path| path.file_name() == Some(std::ffi::OsStr::new(candidate)))
        .ok_or_else(|| {
            format!("pending candidate {candidate:?} is not a recognized sibling file").into()
        })
}

pub(crate) fn compare_pending_revisions(project: &Path, left: &str, right: &str) -> Result<Value> {
    let left_project = Project::read(&pending_candidate(project, left)?)?;
    let right_project = Project::read(&pending_candidate(project, right)?)?;
    let shared_head = left_project.head().min(right_project.head());
    let shared: Vec<_> = (0..=shared_head).collect();
    let left_only: Vec<_> = ((shared_head + 1)..=left_project.head()).collect();
    let right_only: Vec<_> = ((shared_head + 1)..=right_project.head()).collect();
    let mut divergent = Vec::new();
    for &revision in &shared {
        if left_project.entry(revision)?.parent != right_project.entry(revision)?.parent
            || left_project.board(revision)? != right_project.board(revision)?
        {
            divergent.push(revision);
        }
    }
    Ok(json!({"left":left,"right":right,"shared_revisions":shared,
        "left_only_revisions":left_only,"right_only_revisions":right_only,"divergent_revisions":divergent}))
}

pub(crate) fn recover_pending(project: &Path, candidate: &str, destination: &Path) -> Result<u64> {
    match fs::symlink_metadata(destination) {
        Ok(_) => {
            return Err(format!(
                "recovery destination {} already exists",
                destination.display()
            )
            .into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot inspect recovery destination {}: {error}",
                destination.display()
            )
            .into());
        }
    }
    let restored = Project::read(&pending_candidate(project, candidate)?)?;
    let _lock = super::lock_project(destination)?;
    super::publish_fresh(destination, |out| {
        serde_json::to_writer(out, &restored)?;
        Ok(())
    })?;
    Ok(restored.head())
}

#[cfg(test)]
#[test]
fn invalid_recovery_destination_is_reported_before_candidate_parse_failure() {
    let directory = std::env::temp_dir().join(format!(
        "etchline-recovery-destination-{}",
        std::process::id()
    ));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("board.etch");
    let original = serde_json::to_vec(&Project::default()).unwrap();
    fs::write(&path, &original).unwrap();
    let candidate = sibling(&path, ".pending");
    fs::write(&candidate, b"intentionally truncated").unwrap();
    let output = directory.join("existing output folder");
    fs::create_dir(&output).unwrap();
    let error = recover_pending(&path, "board.etch.pending", &output).unwrap_err();
    assert!(
        error.to_string().contains("existing output folder"),
        "{error}"
    );
    assert!(error.to_string().contains("already exists"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(candidate).unwrap(), b"intentionally truncated");
    assert_eq!(fs::read_dir(output).unwrap().count(), 0);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn known_good_pending_snapshot_recovers_past_a_malformed_history() {
    let directory =
        std::env::temp_dir().join(format!("etchline-damaged-history-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let source = directory.join("source.etch");
    let pending = sibling(&source, ".pending");
    let restored = directory.join("restored.etch");
    let mut backup = Project::default();
    backup
        .apply(0, |board| {
            board.thickness_um = Some(1700);
            Ok(())
        })
        .unwrap();
    backup.checkpoint(1, "known-good".into()).unwrap();
    backup.save_deduplicated_copy(&pending).unwrap();
    let verified_bytes = fs::read(&pending).unwrap();
    let verified = Project::read(&pending).unwrap();
    let mut damaged: Value = serde_json::from_slice(&verified_bytes).unwrap();
    damaged["revisions"][0]["snapshot_id"] = json!("missing");
    let original = serde_json::to_vec(&damaged).unwrap();
    fs::write(&source, &original).unwrap();
    assert!(Project::read(&source).is_err());
    assert_eq!(
        recover_pending(&source, "source.etch.pending", &restored).unwrap(),
        1
    );
    let saved = Project::read(&restored).unwrap();
    assert_eq!(saved.history_report(), verified.history_report());
    assert_eq!(saved.board(1).unwrap(), verified.board(1).unwrap());
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read(pending).unwrap(), verified_bytes);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn recovers_the_selected_save_as_a_fresh_project() {
    let dir = std::env::temp_dir().join(format!("etchline-recover-pending-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("source.etch");
    let destination = dir.join("restored.etch");
    let candidate = "source.etch.pending-42-7";
    let candidate_path = dir.join(candidate);
    let original = serde_json::to_vec(&Project::default()).unwrap();
    fs::write(&source, &original).unwrap();
    let mut saved = Project::default();
    saved
        .apply(0, |board| {
            board.thickness_um = Some(1700);
            Ok(())
        })
        .unwrap();
    saved.checkpoint(1, "saved".into()).unwrap();
    saved.apply(1, |_| Ok(())).unwrap();
    let saved_bytes = serde_json::to_vec(&saved).unwrap();
    fs::write(&candidate_path, &saved_bytes).unwrap();
    assert!(recover_pending(&source, "../source.etch", &destination).is_err());
    assert!(!destination.exists());
    assert_eq!(
        recover_pending(&source, candidate, &destination).unwrap(),
        2
    );
    let recovered = Project::read(&destination).unwrap();
    assert_eq!(recovered.head(), saved.head());
    assert_eq!(recovered.checkpoints(), saved.checkpoints());
    assert_eq!(recovered.board(2).unwrap(), saved.board(2).unwrap());
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&candidate_path).unwrap(), saved_bytes);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn pending_revision_inventory_distinguishes_shared_and_exclusive_revisions() {
    let dir =
        std::env::temp_dir().join(format!("etchline-pending-inventory-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("board.etch");
    let mut left = Project::default();
    left.apply(0, |_| Ok(())).unwrap();
    left.apply(1, |_| Ok(())).unwrap();
    let mut right = left.clone();
    right
        .apply(2, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })
        .unwrap();
    let first = sibling(&source, ".pending-12-1");
    let second = sibling(&source, ".pending-12-2");
    let before = [
        serde_json::to_vec(&left).unwrap(),
        serde_json::to_vec(&right).unwrap(),
    ];
    fs::write(&first, &before[0]).unwrap();
    fs::write(&second, &before[1]).unwrap();
    let report = compare_pending_revisions(
        &source,
        "board.etch.pending-12-1",
        "board.etch.pending-12-2",
    )
    .unwrap();
    assert_eq!(report["shared_revisions"], json!([0, 1, 2]));
    assert_eq!(report["left_only_revisions"], json!([]));
    assert_eq!(report["right_only_revisions"], json!([3]));
    assert_eq!(report["divergent_revisions"], json!([]));
    assert_eq!(fs::read(first).unwrap(), before[0]);
    assert_eq!(fs::read(second).unwrap(), before[1]);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn recovery_preview_separates_missing_snapshots_from_readable_revisions() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let directory = std::env::temp_dir().join(format!(
        "etchline-partial-recovery-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    let source = directory.join("source.etch");
    let mut project = Project::default();
    project.apply(0, |_| Ok(())).unwrap();
    project
        .apply(1, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })
        .unwrap();
    project.save_deduplicated_copy(&source).unwrap();
    let original = fs::read(&source).unwrap();
    let mut candidate: Value = serde_json::from_slice(&original).unwrap();
    let id = candidate["revisions"][2]["snapshot_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        candidate["snapshots"]
            .as_object_mut()
            .unwrap()
            .remove(&id)
            .is_some()
    );
    let pending = sibling(&source, ".pending");
    let broken = serde_json::to_vec(&candidate).unwrap();
    fs::write(&pending, &broken).unwrap();
    let report = pending_report(&source).unwrap();
    let candidate = &report["candidates"][0];
    assert_eq!(candidate["status"], "invalid");
    assert_eq!(candidate["readable_revisions"], json!([0, 1]));
    assert_eq!(
        candidate["unusable_revisions"],
        json!([{
            "kind": "invalid_board", "revision": 2, "message": format!("Missing board snapshot {id}"),
        }])
    );
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read(pending).unwrap(), broken);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn copied_recovery_candidate_survives_removal_of_its_sibling() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let directory = std::env::temp_dir().join(format!(
        "etchline-copy-recovery-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let original = directory.join("original");
    let copied = directory.join("copied");
    fs::create_dir_all(&original).unwrap();
    fs::create_dir(&copied).unwrap();
    let source = original.join("board.etch");
    let destination = copied.join("board.etch");
    let mut project = Project::default();
    fs::write(&source, serde_json::to_vec(&project).unwrap()).unwrap();
    project.apply(0, |_| Ok(())).unwrap();
    let first = sibling(&source, ".pending-1-1");
    fs::write(&first, serde_json::to_vec(&project).unwrap()).unwrap();
    project
        .apply(1, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })
        .unwrap();
    let second = sibling(&source, ".pending-1-2");
    fs::write(&second, serde_json::to_vec(&project).unwrap()).unwrap();
    for file in [&source, &first, &second] {
        fs::copy(file, copied.join(file.file_name().unwrap())).unwrap();
    }

    let before = pending_report(&destination).unwrap();
    assert_eq!(before, pending_report(&source).unwrap());
    assert_eq!(before["candidates"].as_array().unwrap().len(), 2);
    fs::remove_file(copied.join(first.file_name().unwrap())).unwrap();
    let remaining = pending_report(&destination).unwrap();
    assert_eq!(remaining["candidates"], json!([before["candidates"][1]]));
    assert_eq!(remaining["candidates"][0]["status"], "readable");
    assert_eq!(remaining["candidates"][0]["head"], 2);
    assert_eq!(
        recover_pending(
            &destination,
            second.file_name().unwrap().to_str().unwrap(),
            &copied.join("recovered.etch")
        )
        .unwrap(),
        2
    );
    assert_eq!(pending_report(&source).unwrap(), before);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn recovery_inventory_separates_saved_checkpoint_names_from_unnamed_candidates() {
    let directory =
        std::env::temp_dir().join(format!("etchline-recovery-names-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let path = directory.join("board.etch");
    let mut project = Project::default();
    project.checkpoint(0, "alpha".into()).unwrap();
    project.apply(0, |_| Ok(())).unwrap();
    project.checkpoint(1, "beta".into()).unwrap();
    project.apply(1, |_| Ok(())).unwrap();
    let named = sibling(&path, ".pending-7-1");
    let unnamed = sibling(&path, ".pending-7-2");
    fs::write(named, serde_json::to_vec(&project).unwrap()).unwrap();
    fs::write(unnamed, serde_json::to_vec(&Project::default()).unwrap()).unwrap();
    let report = pending_report(&path).unwrap();
    assert_eq!(report["candidates"][0]["head"], 2);
    assert_eq!(
        report["candidates"][0]["checkpoints"],
        json!({"alpha":0,"beta":1})
    );
    assert_eq!(report["candidates"][1]["head"], 0);
    assert_eq!(
        report["candidates"][1]["candidate"],
        "board.etch.pending-7-2"
    );
    assert!(report["candidates"][1].get("checkpoints").is_none());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn pending_report_groups_identical_snapshots_and_keeps_distinct_revisions() {
    let dir = std::env::temp_dir().join(format!("etchline-pending-groups-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("board.etch");
    let mut first = Project::default();
    first.apply(0, |_| Ok(())).unwrap();
    let first_bytes = serde_json::to_vec(&first).unwrap();
    fs::write(sibling(&source, ".pending-11-1"), &first_bytes).unwrap();
    fs::write(sibling(&source, ".pending-11-2"), &first_bytes).unwrap();
    let mut second = first.clone();
    second
        .apply(1, |board| {
            board.thickness_um = Some(1600);
            Ok(())
        })
        .unwrap();
    fs::write(
        sibling(&source, ".pending-11-3"),
        serde_json::to_vec(&second).unwrap(),
    )
    .unwrap();

    let rows = pending_report(&source).unwrap()["candidates"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0]["source_names"],
        json!(["board.etch.pending-11-1", "board.etch.pending-11-2"])
    );
    assert_eq!(rows[0]["head"], 1);
    assert_eq!(rows[1]["candidate"], "board.etch.pending-11-3");
    assert_eq!(rows[1]["head"], 2);
    assert_eq!(
        recover_pending(
            &source,
            "board.etch.pending-11-2",
            &dir.join("restored.etch")
        )
        .unwrap(),
        1
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn pending_report_distinguishes_readable_and_incomplete_unicode_siblings() {
    let dir = std::env::temp_dir().join(format!("etchline-pending-inspect-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let project = dir.join("基板.etch");
    fs::write(
        sibling(&project, ".pending"),
        serde_json::to_vec(&Project::default()).unwrap(),
    )
    .unwrap();
    fs::write(sibling(&project, ".pending-fresh-8-1"), b"{").unwrap();
    fs::write(sibling(&project, ".pending-unrelated"), b"{").unwrap();
    fs::create_dir(sibling(&project, ".pending-9-3")).unwrap();
    let report = pending_report(&project).unwrap();
    let candidates = report["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        candidates[0],
        json!({"candidate":"基板.etch.pending","status":"readable","head":0})
    );
    assert_eq!(candidates[1]["candidate"], "基板.etch.pending-fresh-8-1");
    assert_eq!(candidates[1]["status"], "invalid");
    assert!(!project.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn interrupted_snapshot_publication_preserves_revision_and_index_in_both_formats() {
    use super::{SaveStep, finish_atomic_with, metadata};
    use std::fs::File;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = std::env::temp_dir().join(format!(
        "etchline-recovery-formats-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    for name in ["legacy", "deduplicated"] {
        let source = directory.join(format!("{name}.etch"));
        let restored = directory.join(format!("{name}-restored.etch"));
        let pending = sibling(&source, ".pending");
        let mut committed = Project::default();
        committed
            .apply(0, |board| {
                board.thickness_um = Some(1600);
                Ok(())
            })
            .unwrap();
        if name == "deduplicated" {
            committed.save_deduplicated_copy(&source).unwrap();
        } else {
            super::write_atomic(&source, |file| {
                serde_json::to_writer(file, &committed)?;
                Ok(())
            })
            .unwrap();
        }
        let original = fs::read(&source).unwrap();
        assert_eq!(
            metadata::read(&source, true).unwrap()["cache"]["status"],
            "rebuilt"
        );
        let cache_path = sibling(&source, ".etchline-topology-index.json");
        let cached = fs::read(&cache_path).unwrap();
        let mut staged = Project::read(&source).unwrap();
        staged
            .apply(1, |board| {
                board.thickness_um = Some(2000);
                Ok(())
            })
            .unwrap();
        let file = File::create(&pending).unwrap();
        let error = finish_atomic_with(
            &source,
            &pending,
            file,
            |out| {
                serde_json::to_writer(out, &staged)?;
                Ok(())
            },
            |step| {
                if step == SaveStep::Replace {
                    return Err("injected interruption before replace".into());
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "injected interruption before replace");
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&cache_path).unwrap(), cached);
        assert!(!pending.exists());
        let reused = metadata::read(&source, true).unwrap();
        assert_eq!(reused["revision"], 1);
        assert_eq!(reused["cache"]["status"], "hit");

        fs::write(&pending, serde_json::to_vec(&staged).unwrap()).unwrap();
        let report = pending_report(&source).unwrap();
        assert_eq!(report["candidates"][0]["status"], "readable");
        assert_eq!(report["candidates"][0]["head"], 2);
        recover_pending(
            &source,
            pending.file_name().unwrap().to_str().unwrap(),
            &restored,
        )
        .unwrap();
        assert_eq!(
            Project::read(&restored)
                .unwrap()
                .board(2)
                .unwrap()
                .thickness_um,
            Some(2000)
        );
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&cache_path).unwrap(), cached);
    }
    fs::remove_dir_all(directory).unwrap();
}
