use super::{DESCRIPTOR_VERSION, Descriptor, publication};
use crate::model::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub(super) const MANIFEST: &str = "snapshot-manifest.json";
const DESCRIPTOR: &str = "workspace.json";

#[derive(Deserialize, Serialize)]
struct Entry {
    kind: String,
    role: String,
    path: String,
    required: bool,
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    affects: Vec<String>,
}

#[derive(Deserialize)]
struct SavedManifest {
    format: u32,
    inputs: Vec<Entry>,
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
        kind: kind.to_owned(),
        role: role.to_owned(),
        path,
        required,
        sha256,
        affects: Vec::new(),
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
            let mut entry = copy_input(
                stage,
                "input",
                &input.role,
                &input.path,
                format!("inputs/{index}-{}/{name}", input.role),
                input.required,
            )?;
            entry.affects.clone_from(&input.affects);
            inputs.push(json!({"role":entry.role,"path":entry.path,"required":entry.required,"affects":entry.affects}));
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

pub(super) fn drift(descriptor: &Descriptor, manifest: &Path) -> Result<Value> {
    let saved: SavedManifest = serde_json::from_reader(fs::File::open(manifest)?)?;
    if saved.format != 1 {
        return Err("Unsupported workspace snapshot manifest version".into());
    }
    let previous: BTreeMap<_, _> = saved
        .inputs
        .iter()
        .filter(|input| input.kind == "input" && !input.required)
        .map(|input| (input.role.as_str(), input))
        .collect();
    let current: BTreeMap<_, _> = descriptor
        .inputs
        .iter()
        .filter(|input| !input.required)
        .map(|input| (input.role.as_str(), input))
        .collect();
    let roles: BTreeSet<_> = previous.keys().chain(current.keys()).copied().collect();
    let mut changed = Vec::new();
    let mut affected = BTreeSet::new();
    for role in roles {
        let old = previous.get(role);
        let new = current.get(role);
        let before = old.and_then(|entry| entry.sha256.as_deref());
        let after = if let Some(input) = new {
            match fs::metadata(&input.path) {
                Ok(metadata) if metadata.is_file() => {
                    Some(publication::member(&input.path)?.sha256)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
                Ok(_) => return Err(format!("Optional input {role:?} must be a file").into()),
            }
        } else {
            None
        };
        let old_affects: BTreeSet<_> = old.into_iter().flat_map(|entry| &entry.affects).collect();
        let new_affects: BTreeSet<_> = new.into_iter().flat_map(|entry| &entry.affects).collect();
        if before == after.as_deref() && old_affects == new_affects {
            continue;
        }
        affected.extend(old_affects.union(&new_affects).map(|role| role.as_str()));
        changed.push(
            json!({"role":role,"path":new.map(|input| crate::native_path::encode(&input.path)),
            "previous_sha256":before,"current_sha256":after}),
        );
    }
    let regenerate: Vec<_> = affected
        .into_iter()
        .map(|role| {
            json!({"role":role,"relative":descriptor.artifact_roles.get(role)
            .map(|path| crate::native_path::encode(path))})
        })
        .collect();
    Ok(json!({"changed_inputs":changed,"regenerate":regenerate}))
}
