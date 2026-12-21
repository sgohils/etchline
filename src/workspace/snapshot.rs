use super::{DESCRIPTOR_VERSION, Descriptor, publication};
use crate::model::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

pub(super) const MANIFEST: &str = "snapshot-manifest.json";
const DESCRIPTOR: &str = "workspace.json";

#[derive(Serialize)]
struct Entry {
    kind: &'static str,
    role: String,
    path: String,
    required: bool,
    sha256: Option<String>,
}

fn copy_input(
    stage: &Path,
    kind: &'static str,
    role: &str,
    source: &Path,
    path: String,
    required: bool,
) -> Result<Entry> {
    let destination = stage.join(&path);
    let parent = destination
        .parent()
        .ok_or("Snapshot file must have a parent")?;
    let sha256 = match fs::metadata(source) {
        Ok(metadata) if metadata.is_file() => {
            fs::create_dir_all(parent)?;
            fs::copy(source, &destination)?;
            let copied = publication::member(&destination)?;
            if copied != publication::member(source)? {
                return Err(format!("Snapshot input {role:?} changed during copying").into());
            }
            Some(copied.sha256)
        }
        Err(error) if !required && error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Could not copy snapshot input {role:?}. {error}").into()),
        Ok(_) => return Err(format!("Snapshot input {role:?} must be a file").into()),
    };
    Ok(Entry {
        kind,
        role: role.to_owned(),
        path,
        required,
        sha256,
    })
}

pub(super) fn write(descriptor: &Descriptor, directory: &Path) -> Result<Value> {
    let directory = std::path::absolute(directory)?;
    publication::publish_fresh_directory(&directory, |stage| {
        let mut entries = vec![copy_input(
            stage,
            "project",
            "project",
            descriptor.project(),
            "board.etch".to_owned(),
            true,
        )?];
        let mut catalogs = Vec::new();
        for (index, catalog) in descriptor.catalogs().iter().enumerate() {
            let entry = copy_input(
                stage,
                "catalog",
                &catalog.name,
                &catalog.path,
                format!("catalogs/{index}-{}.json", catalog.name),
                true,
            )?;
            catalogs.push(json!({"name":catalog.name,"path":entry.path}));
            entries.push(entry);
        }
        let mut inputs = Vec::new();
        for (index, input) in descriptor.inputs.iter().enumerate() {
            let name = input
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Snapshot inputs must have a UTF-8 filename")?;
            let entry = copy_input(
                stage,
                "input",
                &input.role,
                &input.path,
                format!("inputs/{index}-{}/{name}", input.role),
                input.required,
            )?;
            inputs.push(json!({"role":entry.role,"path":entry.path,"required":entry.required}));
            entries.push(entry);
        }
        let saved = json!({"version":DESCRIPTOR_VERSION,"project":"board.etch","artifacts":"artifacts",
            "catalogs":catalogs,"inputs":inputs,"artifact_roles":descriptor.artifact_roles,
            "active_publications":descriptor.active_publications});
        fs::write(stage.join(DESCRIPTOR), serde_json::to_vec_pretty(&saved)?)?;
        fs::write(
            stage.join(MANIFEST),
            serde_json::to_vec_pretty(&json!({
                "format":1,"descriptor":DESCRIPTOR,"inputs":entries
            }))?,
        )?;
        Ok(())
    })?;
    Ok(json!({"directory":crate::native_path::encode(&directory),
        "descriptor":crate::native_path::encode(&directory.join(DESCRIPTOR)),
        "manifest":crate::native_path::encode(&directory.join(MANIFEST))}))
}
