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
