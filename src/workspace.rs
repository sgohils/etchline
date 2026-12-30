pub mod offline_review;
pub(crate) mod publication;
mod snapshot;

use crate::error::CallError;
use crate::model::{Result, id};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};

const DESCRIPTOR_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    project: PathBuf,
    artifacts: Option<PathBuf>,
    #[serde(default)]
    catalogs: Vec<CatalogRegistration>,
    #[serde(default)]
    inputs: Vec<InputRegistration>,
    #[serde(default)]
    artifact_roles: BTreeMap<String, PathBuf>,
    #[serde(default)]
    active_publications: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRegistration {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputRegistration {
    role: String,
    path: PathBuf,
    #[serde(default = "required_by_default")]
    required: bool,
    #[serde(default)]
    affects: Vec<String>,
}

fn required_by_default() -> bool {
    true
}

/// A local descriptor with a project path resolved from its own directory.
pub struct Descriptor {
    source: PathBuf,
    project: PathBuf,
    artifacts: Option<PathBuf>,
    catalogs: Vec<CatalogRegistration>,
    inputs: Vec<InputRegistration>,
    artifact_roles: BTreeMap<String, PathBuf>,
    active_publications: Vec<PathBuf>,
}

impl Descriptor {
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let source = std::path::absolute(path).map_err(|error| descriptor_error(path, error))?;
        let file = File::open(&source).map_err(|error| descriptor_error(&source, error))?;
        let mut document: Document = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| descriptor_error(&source, error))?;
        if document.version != DESCRIPTOR_VERSION {
            return Err(descriptor_error(
                &source,
                format!(
                    "Unsupported workspace descriptor version {}",
                    document.version
                ),
            )
            .into());
        }
        if document.project.as_os_str().is_empty() {
            return Err(descriptor_error(&source, "Workspace project path cannot be empty").into());
        }
        let directory = source.parent().ok_or_else(|| {
            descriptor_error(&source, "Workspace descriptor must have a parent directory")
        })?;
        let project = directory.join(document.project);
        if document
            .artifacts
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty())
        {
            return Err(
                descriptor_error(&source, "Workspace artifact path cannot be empty").into(),
            );
        }
        let artifacts = document
            .artifacts
            .map(|path| project.parent().unwrap_or(directory).join(path));
        let mut names = BTreeMap::new();
        for (index, registration) in document.catalogs.iter_mut().enumerate() {
            id(&registration.name).map_err(|error| {
                descriptor_error(
                    &source,
                    format!("Invalid catalog name in registration {index}. {error}"),
                )
            })?;
            if let Some(prior) = names.insert(registration.name.clone(), index) {
                let mut error = CallError::new(
                    "conflicting_options",
                    format!(
                        "Catalog name {} is registered more than once.",
                        registration.name
                    ),
                )
                .at("workspace");
                error.paths = vec![
                    format!("/catalogs/{prior}/name"),
                    format!("/catalogs/{index}/name"),
                ];
                error.path = error.paths.last().cloned();
                error.details = Some(json!({"descriptor":crate::native_path::encode(&source),
                    "name":registration.name,"entries":[prior,index]}));
                return Err(error.into());
            }
            if registration.path.as_os_str().is_empty() {
                return Err(descriptor_error(
                    &source,
                    format!("Catalog {} needs a file path.", registration.name),
                )
                .into());
            }
            registration.path = directory.join(&registration.path);
        }
        let mut input_roles = std::collections::BTreeSet::new();
        for input in &mut document.inputs {
            if !input_roles.insert(input.role.clone()) {
                return Err(descriptor_error(
                    &source,
                    format!("Repeated input role {}.", input.role),
                )
                .into());
            }
            if let Some(unknown) = input
                .affects
                .iter()
                .find(|role| !document.artifact_roles.contains_key(*role))
            {
                return Err(descriptor_error(
                    &source,
                    format!(
                        "Input {} refers to unknown artifact role {unknown}.",
                        input.role
                    ),
                )
                .into());
            }
            id(&input.role).map_err(|error| descriptor_error(&source, error))?;
            if input.path.as_os_str().is_empty() {
                return Err(descriptor_error(
                    &source,
                    format!("Input {} needs a file path.", input.role),
                )
                .into());
            }
            input.path = directory.join(&input.path);
        }
        for (role, location) in &document.artifact_roles {
            id(role).map_err(|error| descriptor_error(&source, error))?;
            if !is_relative_file(location) {
                return Err(descriptor_error(
                    &source,
                    format!(
                        "Artifact role {role} needs a relative path under the artifact directory."
                    ),
                )
                .into());
            }
        }
        if document
            .active_publications
            .iter()
            .any(|path| !is_relative_file(path))
        {
            return Err(descriptor_error(
                &source,
                "An active publication needs a relative artifact directory.",
            )
            .into());
        }
        Ok(Self {
            source,
            project,
            artifacts,
            catalogs: document.catalogs,
            inputs: document.inputs,
            artifact_roles: document.artifact_roles,
            active_publications: document.active_publications,
        })
    }

    pub fn write_snapshot(&self, directory: &Path) -> Result<serde_json::Value> {
        snapshot::write(self, directory)
    }

    pub fn input_drift(&self, manifest: &Path) -> Result<serde_json::Value> {
        snapshot::drift(self, manifest)
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The descriptor's optional artifact directory, relative to the project.
    pub fn artifacts(&self) -> Option<&Path> {
        self.artifacts.as_deref()
    }

    pub fn catalogs(&self) -> &[CatalogRegistration] {
        &self.catalogs
    }
}

fn descriptor_error(path: &Path, error: impl std::fmt::Display) -> CallError {
    CallError::new(
        "input_file",
        format!("Could not read workspace {}. {error}", path.display()),
    )
    .at("workspace")
}

pub fn default_artifacts(project: &Path) -> PathBuf {
    let mut path = project.as_os_str().to_owned();
    path.push(".artifacts");
    PathBuf::from(path)
}

fn effective_artifacts(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit: Option<&Path>,
) -> std::io::Result<(PathBuf, &'static str)> {
    Ok(if let Some(path) = explicit {
        (std::path::absolute(path)?, "flag")
    } else if let Some(path) = descriptor.and_then(Descriptor::artifacts) {
        (path.to_owned(), "descriptor")
    } else {
        (default_artifacts(project), "built_in")
    })
}

pub fn configuration(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_artifacts: Option<&Path>,
    explicit_catalogs: &[PathBuf],
) -> Result<serde_json::Value> {
    let project = std::path::absolute(project)?;
    let (artifacts, artifact_source) =
        effective_artifacts(&project, descriptor, explicit_artifacts)?;
    let (catalogs, catalog_source) = if !explicit_catalogs.is_empty() {
        let entries = explicit_catalogs
            .iter()
            .map(|path| Ok(json!({"path":crate::native_path::encode(&std::path::absolute(path)?)})))
            .collect::<std::io::Result<Vec<_>>>()?;
        (entries, "flag")
    } else if let Some(descriptor) =
        descriptor.filter(|descriptor| !descriptor.catalogs().is_empty())
    {
        let entries = descriptor.catalogs().iter().map(|catalog| {
            json!({"name":catalog.name,"path":crate::native_path::encode(&catalog.path)})
        }).collect();
        (entries, "descriptor")
    } else {
        (Vec::new(), "built_in")
    };
    let mut report = json!({
        "descriptor":descriptor.map(|descriptor| crate::native_path::encode(descriptor.source())),
        "project":{"path":crate::native_path::encode(&project),
            "source":if descriptor.is_some() { "descriptor" } else { "argument" }},
        "artifacts":{"path":crate::native_path::encode(&artifacts),"source":artifact_source},
        "catalogs":{"entries":catalogs,"source":catalog_source}
    });
    if explicit_artifacts.is_some()
        && let Some(default) = descriptor.and_then(Descriptor::artifacts)
        && default != artifacts.as_path()
    {
        report["overridden_artifact_directory"] = json!({
            "path":crate::native_path::encode(default),"source":"descriptor"
        });
    }
    Ok(report)
}

/// Inspect declared input paths without opening project state or publishing artifacts.
pub fn preflight(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_catalogs: &[PathBuf],
) -> Result<serde_json::Value> {
    let mut unresolved = Vec::new();
    let mut ready = true;
    let mut inspect = |role: &str, path: &Path, required: bool| {
        let (status, message) = match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => return,
            Ok(_) => ("not_a_file", None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => ("missing", None),
            Err(error) => ("unavailable", Some(error.to_string())),
        };
        ready &= !required;
        let mut issue = json!({
            "role":role,"path":crate::native_path::encode(path),"required":required,"status":status
        });
        if let Some(message) = message {
            issue["message"] = json!(message);
        }
        unresolved.push(issue);
    };
    inspect("project", &std::path::absolute(project)?, true);
    if let Some(descriptor) = descriptor {
        if explicit_catalogs.is_empty() {
            for catalog in descriptor.catalogs() {
                inspect(&catalog.name, &catalog.path, true);
            }
        }
        for input in &descriptor.inputs {
            inspect(&input.role, &input.path, input.required);
        }
    }
    for path in explicit_catalogs {
        inspect("catalog", &std::path::absolute(path)?, true);
    }
    Ok(json!({"ready":ready,"unresolved":unresolved}))
}

pub fn artifact_roles(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_artifacts: Option<&Path>,
) -> Result<serde_json::Value> {
    let project = std::path::absolute(project)?;
    let (directory, source) = effective_artifacts(&project, descriptor, explicit_artifacts)?;
    let roles: BTreeMap<_, _> = descriptor
        .into_iter()
        .flat_map(|descriptor| &descriptor.artifact_roles)
        .map(|(role, relative)| {
            let path = directory.join(relative);
            (
                role,
                json!({"path":crate::native_path::encode(&path),
                "relative":crate::native_path::encode(relative),"present":path.is_file()}),
            )
        })
        .collect();
    Ok(
        json!({"artifacts":{"path":crate::native_path::encode(&directory),"source":source},
        "roles":roles}),
    )
}

pub(crate) fn is_relative_file(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::Normal(_)))
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

pub(crate) fn project_directory(project: &Path) -> Result<PathBuf> {
    let project = std::path::absolute(project)?;
    let parent = project
        .parent()
        .ok_or("Project path must have a parent directory")?;
    Ok(parent.canonicalize()?)
}

pub(crate) fn report_reference(
    project: &Path,
    report: &serde_json::Value,
) -> Result<Option<serde_json::Value>> {
    let Some(report) = crate::native_path::decode(report) else {
        return Ok(None);
    };
    let directory = project_directory(project)?;
    let report = report.canonicalize()?;
    Ok(report
        .strip_prefix(directory)
        .ok()
        .filter(|path| is_relative_file(path))
        .map(|path| json!({"base":"project_directory","path":crate::native_path::encode(path)})))
}

pub fn resolve_report(project: &Path, reference: &serde_json::Value) -> Result<serde_json::Value> {
    if reference["base"] != "project_directory" {
        return Err(CallError::new(
            "invalid_arguments",
            "Expected a project_directory report reference.",
        )
        .at("report_ref")
        .into());
    }
    let path = crate::native_path::decode(&reference["path"])
        .filter(|path| is_relative_file(path))
        .ok_or_else(|| {
            CallError::new("invalid_arguments", "Expected a relative report path.").at("report_ref")
        })?;
    let directory = project_directory(project)?;
    let path = directory.join(path);
    let exists = match path.canonicalize() {
        Ok(resolved) if resolved.starts_with(&directory) => resolved.is_file(),
        Ok(_) => {
            return Err(CallError::new(
                "invalid_arguments",
                "Report reference resolves outside the project directory.",
            )
            .at("report_ref")
            .into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    Ok(json!({"path":crate::native_path::encode(&path),"exists":exists}))
}

struct ManagedPublication {
    directory: PathBuf,
    manifest: publication::Manifest,
}

struct ManagedOutputs {
    directory: PathBuf,
    roles: BTreeMap<String, PathBuf>,
    publications: Vec<ManagedPublication>,
}

impl ManagedOutputs {
    fn scan(
        project: &Path,
        descriptor: Option<&Descriptor>,
        explicit_artifacts: Option<&Path>,
    ) -> Result<Self> {
        let directory = effective_artifacts(
            &std::path::absolute(project)?,
            descriptor,
            explicit_artifacts,
        )?
        .0;
        let roles = descriptor
            .into_iter()
            .flat_map(|descriptor| &descriptor.artifact_roles)
            .filter_map(|(role, relative)| {
                let path = directory.join(relative);
                path.symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_file())
                    .then(|| (role.clone(), path))
            })
            .collect();
        let mut publications = Vec::new();
        if let Ok(manifest) = publication::verify_manifest(&directory) {
            publications.push(ManagedPublication {
                directory: directory.clone(),
                manifest,
            });
        }
        match directory.read_dir() {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if !entry.file_type()?.is_dir() {
                        continue;
                    }
                    let path = entry.path();
                    if !path.join(publication::MANIFEST_NAME).is_file() {
                        continue;
                    }
                    if let Ok(manifest) = publication::verify_manifest(&path) {
                        publications.push(ManagedPublication {
                            directory: path,
                            manifest,
                        });
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        publications.sort_by(|a, b| a.directory.cmp(&b.directory));
        Ok(Self {
            directory,
            roles,
            publications,
        })
    }
}

pub fn managed_artifacts(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_artifacts: Option<&Path>,
) -> Result<serde_json::Value> {
    let managed = ManagedOutputs::scan(project, descriptor, explicit_artifacts)?;
    let roles: BTreeMap<_, _> = managed
        .roles
        .iter()
        .map(|(role, path)| (role, crate::native_path::encode(path)))
        .collect();
    let groups: Vec<_> = managed.publications.iter().map(|publication| {
        json!({"directory":crate::native_path::encode(&publication.directory),
            "source_revision":publication.manifest.source_revision,"files":publication.manifest.files()})
    }).collect();
    Ok(
        json!({"directory":crate::native_path::encode(&managed.directory),"roles":roles,"publications":groups}),
    )
}

/// List obsolete managed publications without changing any files.
pub fn cleanup_preview(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_artifacts: Option<&Path>,
) -> Result<serde_json::Value> {
    let managed = ManagedOutputs::scan(project, descriptor, explicit_artifacts)?;
    let snapshot = crate::project::read_snapshot(project)?;
    let head = snapshot.head();
    let mut digests = BTreeMap::new();
    let mut stale = Vec::new();
    for group in &managed.publications {
        let (Some(revision), Some(digest)) =
            (group.manifest.source_revision, &group.manifest.board_sha256)
        else {
            continue;
        };
        if revision >= head
            || snapshot
                .checkpoints()
                .values()
                .any(|saved| *saved == revision)
            || group.directory == managed.directory
            || managed
                .roles
                .values()
                .any(|path| path.starts_with(&group.directory))
            || descriptor.is_some_and(|descriptor| {
                descriptor
                    .active_publications
                    .iter()
                    .any(|path| managed.directory.join(path) == group.directory)
            })
        {
            continue;
        }
        let Ok(board) = snapshot.board(revision) else {
            continue;
        };
        let actual = match digests.entry(revision) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(crate::project::snapshot_digest(board)?)
            }
        };
        if digest == actual {
            stale.push(
                json!({"directory":crate::native_path::encode(&group.directory),
                "source_revision":revision,"files":group.manifest.files()}),
            );
        }
    }
    Ok(json!({"revision":head,"stale_publications":stale}))
}

/// Verify that configured workspace files can actually be opened without saving them.
pub fn verify(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_catalogs: &[PathBuf],
) -> Result<serde_json::Value> {
    let mut report = preflight(project, descriptor, explicit_catalogs)?;
    let project = std::path::absolute(project)?;
    let mut checks = Vec::new();
    let mut record = |kind: &str, role: &str, path: &Path, result: Result<()>| {
        let mut check = json!({"kind":kind,"role":role,
            "path":crate::native_path::encode(path),"valid":result.is_ok()});
        if let Err(error) = result {
            check["message"] = json!(error.to_string());
        }
        checks.push(check);
    };
    if project.is_file() {
        record(
            "project",
            "project",
            &project,
            crate::project::read_snapshot(&project).map(|_| ()),
        );
    }
    if explicit_catalogs.is_empty() {
        for catalog in descriptor.into_iter().flat_map(Descriptor::catalogs) {
            if catalog.path.is_file() {
                record(
                    "catalog",
                    &catalog.name,
                    &catalog.path,
                    crate::library::Catalog::open(&catalog.path).map(|_| ()),
                );
            }
        }
    } else {
        for path in explicit_catalogs {
            let path = std::path::absolute(path)?;
            if path.is_file() {
                record(
                    "catalog",
                    "catalog",
                    &path,
                    crate::library::Catalog::open(&path).map(|_| ()),
                );
            }
        }
    }
    report["ready"] =
        json!(report["ready"] == true && checks.iter().all(|check| check["valid"] == true));
    report["checks"] = json!(checks);
    Ok(report)
}
