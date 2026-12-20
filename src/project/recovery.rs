use super::{Project, sibling};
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

pub(crate) fn pending_report(project: &Path) -> Result<Value> {
    let candidates: Vec<_> = pending_paths(project)?
        .into_iter()
        .map(|path| {
            let candidate = path
                .file_name()
                .expect("directory entry has a name")
                .to_string_lossy();
            match Project::read(&path) {
                Ok(project) => {
                    json!({"candidate":candidate,"status":"readable","head":project.head()})
                }
                Err(error) => {
                    json!({"candidate":candidate,"status":"invalid","message":error.to_string()})
                }
            }
        })
        .collect();
    Ok(json!({"candidates":candidates}))
}

pub(crate) fn recover_pending(project: &Path, candidate: &str, destination: &Path) -> Result<u64> {
    let path = pending_paths(project)?
        .into_iter()
        .find(|path| path.file_name() == Some(std::ffi::OsStr::new(candidate)))
        .ok_or("pending candidate is not a recognized sibling file")?;
    let restored = Project::read(&path)?;
    let _lock = super::lock_project(destination)?;
    super::publish_fresh(destination, |out| {
        serde_json::to_writer(out, &restored)?;
        Ok(())
    })?;
    Ok(restored.head())
}

#[cfg(test)]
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
